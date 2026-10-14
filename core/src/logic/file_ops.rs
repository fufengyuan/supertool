use serde_json::{Value, json};

impl super::CoreService {
    pub async fn get_app_path(&self) -> Result<Value, String> {
        Ok(json!(self.app_dir.to_string_lossy()))
    }
    pub async fn read_file_content(&self, path: &str) -> Result<Value, String> {
        match std::fs::read_to_string(path) {
            Ok(content) => Ok(json!({"success": true, "content": content})),
            Err(e) => Ok(json!({"success": false, "error": e.to_string()})),
        }
    }
    pub async fn read_directory(&self, path: &str) -> Result<Value, String> {
        match std::fs::read_dir(path) {
            Ok(entries) => {
                let mut result = Vec::new();
                for entry in entries {
                    if let Ok(entry) = entry {
                        let name = entry.file_name().to_string_lossy().to_string();
                        let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
                        result.push(json!({"name": name, "isDirectory": is_dir}));
                    }
                }
                Ok(json!({"success": true, "entries": result}))
            }
            Err(e) => Ok(json!({"success": false, "error": e.to_string()})),
        }
    }
}

/// 清理图片输出目录中超过 `max_age_hours` 的文件；返回删除数量。
///
/// ## 为什么放在 core（而不是各端各写一遍）
///
/// 原先桌面端在 `tauri/src/commands/image.rs::clean_temp_dir`，
/// 我在 Web 接线时**手抄了一份** —— 结果抄丢了 `path.is_file()` 守卫，
/// 且把阈值从 `as_secs() > n*3600` 写成 `as_secs()/3600 >= n`
/// （边界差一小时）。
///
/// 这两个差异都不会报错、也不会让任何测试变红，**只有逐行对照才发现**。
/// 属 CLAUDE.md 第 19 条说的"同一事实两处定义必然漂移"的典型，
/// 所以直接下沉到 core 供三端共用。
///
/// 语义要点（勿"顺手优化"）：
/// - 只删**文件**（子目录跳过——对它 `remove_file` 会失败，混入计数即失准）；
/// - 判定用 `duration > max_age_hours * 3600`（严格大于，且用饱和乘避免溢出）；
/// - 目录不存在返回 0（不是错误）；
/// - 单个文件删除失败**不中断**整体，只是不计入数量。
pub fn clean_image_temp_dir(max_age_hours: u64) -> Result<u64, String> {
    clean_dir_older_than(&crate::logic::data_dir::tmp_dir().join("image"), max_age_hours)
}

/// 清理逻辑本体（**目录可注入**）。
///
/// ★ 为什么必须拆出这个函数：我第一版把测试直接指向真实数据目录
///   `~/.supertool/tmp/image`，其中一个用例传 `max_age_hours = 0`
///   （语义＝"全部删"）—— 结果**删掉了用户真实目录里的 4 个文件**，
///   且无法还原。
///
/// 测试绝不该操作真实数据目录。拆出可注入版本后，
/// 测试一律用 `tempfile::tempdir()`，与运行环境完全隔离。
fn clean_dir_older_than(dir: &std::path::Path, max_age_hours: u64) -> Result<u64, String> {
    if !dir.exists() {
        return Ok(0);
    }
    let now = std::time::SystemTime::now();
    let mut deleted = 0u64;
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let too_old = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok())
            .map(|d| d.as_secs() > max_age_hours.saturating_mul(3600))
            .unwrap_or(false);
        if too_old && std::fs::remove_file(&path).is_ok() {
            deleted += 1;
        }
    }
    Ok(deleted)
}

#[cfg(test)]
mod clean_image_temp_tests {
    //! `clean_dir_older_than` 的守卫与阈值契约。
    //!
    //! ⚠️⚠️ **测试一律用 `tempfile::tempdir()`，绝不用真实数据目录。**
    //!
    //! 我第一版把用例直接指向 `~/.supertool/tmp/image`（真实路径），
    //! 结果 **删掉了该目录里用户的 4 个真实文件，且无法还原**。
    //! 之所以能造成实际破坏，是因为清理函数本身就会 `remove_file`，
    //! 而我把测试指向了生产目录。
    //!
    //! 为此把清理逻辑拆成可注入目录的 `clean_dir_older_than`，
    //! 生产入口 `clean_image_temp_dir` 只是绑定真实目录的薄封装；
    //! 测试只测前者。**今后凡是"会删东西"的函数，都按此模式拆分。**

    use super::clean_dir_older_than;

    #[test]
    fn skips_subdirectories_and_keeps_fresh_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let fresh = dir.join("fresh.tmp");
        std::fs::write(&fresh, b"x").unwrap();
        let sub = dir.join("subdir");
        std::fs::create_dir_all(&sub).unwrap();

        let deleted = clean_dir_older_than(dir, 24).unwrap();
        assert!(fresh.exists(), "刚写入的文件不应被删（max_age=24h）");
        assert!(sub.exists(), "子目录不应被删除");
        assert_eq!(deleted, 0, "不该有文件被删，实际 {}", deleted);
    }

    /// 过期文件被删、子目录仍保留 —— 证明 `is_file()` 守卫独立于阈值生效。
    ///
    /// ⚠️ 阈值取值有坑：条件是与桌面端一致的
    /// `as_secs() > max_age_hours * 3600`（**严格大于**）。
    /// 我先用 `max_age_hours = 0` 期望"删光"，但刚写入的文件
    /// `as_secs() ≈ 0`，`0 > 0` 为 false → **不会删**。
    /// 那**不是**实现 bug 而是原语义（"超过 0 秒"，同一秒内不算超过）——
    /// 是**我的测试假设错了**。故先 sleep 跨过这一秒。
    #[test]
    fn expired_file_deleted_but_dir_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let f = dir.join("old.tmp");
        std::fs::write(&f, b"x").unwrap();
        let sub = dir.join("keepdir");
        std::fs::create_dir_all(&sub).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));

        let deleted = clean_dir_older_than(dir, 0).unwrap();
        assert!(!f.exists(), "与 now 相差 ≥1 秒的文件，在 max_age=0 时应被删");
        assert!(sub.exists(), "即使 max_age=0，子目录也不该被删");
        assert_eq!(deleted, 1, "应恰好删 1 个文件，实际 {}", deleted);
    }

    /// 目录不存在时返回 0（不是错误）——保持原语义。
    #[test]
    fn missing_dir_returns_zero() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("nope");
        assert_eq!(clean_dir_older_than(&missing, 24).unwrap(), 0);
    }

    /// 极大阈值 ⇒ 任何文件都不过期 ⇒ 不删。
    #[test]
    fn huge_threshold_keeps_everything() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let f = dir.join("x.tmp");
        std::fs::write(&f, b"x").unwrap();
        let deleted = clean_dir_older_than(dir, u64::MAX / 7200).unwrap();
        assert!(f.exists(), "超大阈值下不应删除文件");
        assert_eq!(deleted, 0);
    }
}