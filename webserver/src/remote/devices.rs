//! 设备注册表持久化：`~/.supertool/remote-devices.json`。
//!
//! 设备会话（非一次性二维码令牌）落盘，使 `stool serve` / 桌面端重启后配对 Cookie
//! 依然有效。设备 id 即会话凭据（门控按 Cookie 中的设备 id 授权），因此文件以
//! **0600** 权限写入，采用"唯一临时文件 + 原子改名"，崩溃时永不留下半写状态。
//!
//! 容错原则：文件缺失/损坏一律容错为**空表**，而不是拒绝启动——持久化只是可用性
//! 便利，不是安全边界。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::pairing::DeviceSession;

/// 默认设备注册表路径：`<data_dir>/remote-devices.json`。
pub fn default_devices_file(data_dir: &Path) -> PathBuf {
    data_dir.join("remote-devices.json")
}

/// 读取设备表；缺失/损坏/权限不足一律返回空表（绝不 panic）。
pub fn load(file: &Path) -> HashMap<String, DeviceSession> {
    let Ok(content) = std::fs::read_to_string(file) else {
        return HashMap::new();
    };
    match serde_json::from_str::<HashMap<String, DeviceSession>>(&content) {
        Ok(map) => map,
        Err(e) => {
            tracing::warn!(
                "[远程访问] 设备注册表解析失败（按空表处理）: {} — {}",
                file.display(),
                e
            );
            HashMap::new()
        }
    }
}

/// 写入设备表：临时文件 + 原子改名，权限 0600。
///
/// 写失败只记录日志，不向上传播——调用点在请求热路径上，持久化失败不应让配对请求失败。
pub fn save(file: &Path, devices: &HashMap<String, DeviceSession>) -> bool {
    if let Some(parent) = file.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            tracing::error!("[远程访问] 创建设备注册表目录失败: {} — {}", parent.display(), e);
            return false;
        }
    }
    let payload = match serde_json::to_string(devices) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("[远程访问] 序列化设备注册表失败: {}", e);
            return false;
        }
    };
    // 唯一临时文件名：并发写入者各自改名，绝不互相覆盖半写文件
    let temp = temp_path(file);
    if let Err(e) = write_private(&temp, &payload) {
        tracing::error!("[远程访问] 写设备注册表临时文件失败: {} — {}", temp.display(), e);
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    if let Err(e) = std::fs::rename(&temp, file) {
        tracing::error!("[远程访问] 改名设备注册表失败: {} — {}", file.display(), e);
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    true
}

/// 唯一临时路径：`<file>.<pid>.<nanos>.tmp`。
fn temp_path(file: &Path) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut name = file.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".{}.{}.tmp", std::process::id(), nanos));
    file.with_file_name(name)
}

/// 以 0600 权限写入（POSIX 下生效；Windows 忽略 mode 位，与参考实现一致）。
/// 以 0600 权限写文件（含凭据的文件共用此函数，避免各处重复设权限逻辑）。
pub(crate) fn write_private(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(content.as_bytes())?;
    f.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(created_at: i64) -> DeviceSession {
        DeviceSession {
            created_at,
            last_seen_at: created_at,
            user_agent: Some("Mozilla/5.0 TestPhone".into()),
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "supertool-remote-devices-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trips_devices_across_persistence() {
        let dir = temp_dir("roundtrip");
        let file = dir.join("remote-devices.json");
        let devices = HashMap::from([("dev1".to_string(), session(1_000)), ("dev2".to_string(), session(2_000))]);
        assert!(save(&file, &devices));
        let loaded = load(&file);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded["dev1"].created_at, 1_000);
        assert_eq!(loaded["dev2"].user_agent.as_deref(), Some("Mozilla/5.0 TestPhone"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tolerates_missing_file() {
        let dir = temp_dir("missing");
        let file = dir.join("nope.json");
        assert!(load(&file).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tolerates_corrupt_file() {
        let dir = temp_dir("corrupt");
        let file = dir.join("remote-devices.json");
        std::fs::write(&file, "{ this is not json !!!").unwrap();
        assert!(load(&file).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn file_is_owner_only_on_unix() {
        let dir = temp_dir("mode");
        let file = dir.join("remote-devices.json");
        assert!(save(&file, &HashMap::from([("dev".to_string(), session(1))])));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "设备 id 即会话凭据，必须 0600");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn creates_parent_directory_when_absent() {
        let dir = temp_dir("mkdir");
        let file = dir.join("nested/deeper/remote-devices.json");
        assert!(save(&file, &HashMap::new()));
        assert!(file.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn leave_no_temp_files_behind() {
        let dir = temp_dir("notemp");
        let file = dir.join("remote-devices.json");
        save(&file, &HashMap::from([("dev".to_string(), session(1))]));
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "原子改名后不应残留临时文件");
        std::fs::remove_dir_all(&dir).ok();
    }
}
