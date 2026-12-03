/// 系统日志模块 — 同时输出到 stdout 和文件
///
/// 日志文件路径: ~/.supertool/logs/supertool-YYYY-MM-DD.log
/// 与 Electron 版本共享日志目录，每日自动轮转，无需额外依赖。
use log::{Level, Log, Metadata, Record};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct SystemLogger {
    file: Mutex<File>,
    #[allow(dead_code)]
    log_dir: PathBuf,
}

impl SystemLogger {
    /// 创建日志文件并初始化 logger
    pub fn init(supertool_dir: &Path) {
        let log_dir = supertool_dir.join("logs");
        fs::create_dir_all(&log_dir).expect("[SystemLogger] Failed to create log directory");

        // ★ 启动时轮转旧日志（2026-12-03 实测：原本**零清理机制**，
        //   用户目录堆到 299MB / 111 个文件，最早是 6 月底的）。
        //   放在启动时做：日志是排查问题的，清理一次足够，不必每次写入都检查。
        rotate_old_logs(&log_dir, LOG_KEEP_DAYS, LOG_MAX_FILES);

        let log_path = log_dir.join(format!(
            "supertool-{}.log",
            chrono::Local::now().format("%Y-%m-%d")
        ));

        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .expect("[SystemLogger] Failed to open log file");

        let logger = SystemLogger {
            file: Mutex::new(file),
            log_dir,
        };

        let max_level = if cfg!(debug_assertions) {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Info
        };

        log::set_boxed_logger(Box::new(logger))
            .expect("[SystemLogger] Failed to set global logger");
        log::set_max_level(max_level);

        log::info!("[SystemLogger] Log file: {}", log_path.display());
        // 关键：把 `tracing` 宏也写进同一份日志文件。`webserver`（门控/隧道/配对）
        // 全部用 `tracing::info!` 打点，而 `log` 只认 `log::` 宏，两套系统互不相通 ——
        // 不接管的话 webserver 的日志**全部静默丢弃**，隧道/门控问题完全无从排查。
        // 用 `tracing_subscriber` 的 fmt layer + 自定义 writer 追加到同一文件。
        Self::init_tracing_bridge(&log_path, max_level);
    }

    /// 把 `tracing` 事件写入与 `log` 相同的日志文件（行列格式保持一致，便于 grep）。
    ///
    /// `tracing_subscriber` 的全局 subscriber 只能装一次：重复调用会返回错误，此处
    /// 仅记录不 panic（进程内多处初始化时不应因此崩溃）。
    fn init_tracing_bridge(log_path: &Path, level: log::LevelFilter) {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        // `with_filter` 由 `Layer` trait 提供，必须显式引入
        use tracing_subscriber::Layer;

        let tracing_level = match level {
            log::LevelFilter::Off => tracing::level_filters::LevelFilter::OFF,
            log::LevelFilter::Error => tracing::level_filters::LevelFilter::ERROR,
            log::LevelFilter::Warn => tracing::level_filters::LevelFilter::WARN,
            log::LevelFilter::Info => tracing::level_filters::LevelFilter::INFO,
            log::LevelFilter::Debug => tracing::level_filters::LevelFilter::DEBUG,
            log::LevelFilter::Trace => tracing::level_filters::LevelFilter::TRACE,
        };
        let writer = TracingFileWriter {
            path: log_path.to_path_buf(),
        };
        let layer = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_target(true)
            .with_writer(move || writer.clone())
            .with_filter(tracing_level);

        if let Err(e) = tracing_subscriber::registry().with(layer).try_init() {
            // 已初始化过（例如测试或多入口）：不致命
            eprintln!("[SystemLogger] tracing subscriber 已存在，跳过: {}", e);
        }
    }

    /// 供前端 console.log 调用的写入接口
    pub fn write_frontend_log(level: &str, prefix: &str, message: &str) {
        let level_upper = level.to_uppercase();
        let log_level = match level_upper.as_str() {
            "ERROR" => Level::Error,
            "WARN" => Level::Warn,
            "INFO" => Level::Info,
            "DEBUG" => Level::Debug,
            _ => Level::Info,
        };
        log::log!(log_level, "[{}] {}", prefix, message);
    }
}

/// 保留天数：超过则删除。取 30 天——排查"最近为什么出问题"够用，
/// 再久的日志价值低于它占的磁盘（实测 111 个文件里 259MB 是 30 天前的）。
pub const LOG_KEEP_DAYS: u64 = 30;

/// 硬上限文件数（防高频重启把磁盘刷爆）。
pub const LOG_MAX_FILES: usize = 60;

/// 清理 `logs/` 下过旧或过多的日志文件。
///
/// 只删除本程序命名规则的 `.log`（`supertool-*.log` / `gpui-*.log`），
/// 不碰目录里其他文件。任何失败都静默——日志清理绝不能影响启动。
fn rotate_old_logs(dir: &Path, keep_days: u64, max_files: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let now = std::time::SystemTime::now();
    let cutoff = std::time::Duration::from_secs(keep_days.saturating_mul(86400));
    let mut files: Vec<(PathBuf, std::time::SystemTime, u64)> = Vec::new();

    for e in entries.flatten() {
        let path = e.path();
        if !path.is_file() {
            continue;
        }
        // 只处理 .log（不碰 .jsonl、备份等）
        if path.extension().and_then(|s| s.to_str()) != Some("log") {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        files.push((path, meta.modified().unwrap_or(now), meta.len()));
    }

    // 1) 超期删除
    let mut removed = 0usize;
    let mut freed = 0u64;
    files.retain(|(path, mtime, size)| {
        let too_old = now
            .duration_since(*mtime)
            .map(|age| age > cutoff)
            .unwrap_or(false);
        if too_old && fs::remove_file(path).is_ok() {
            removed += 1;
            freed += *size;
            return false;
        }
        true
    });

    // 2) 仍然过多 → 按 mtime 旧者先删
    let mut removed_extra = 0usize;
    if files.len() > max_files {
        files.sort_by_key(|(_, mtime, _)| *mtime);
        let excess = files.len() - max_files;
        for (path, _, size) in files.iter().take(excess) {
            if fs::remove_file(path).is_ok() {
                removed_extra += 1;
                freed += *size;
            }
        }
    }

    if removed > 0 || removed_extra > 0 {
        // 注意：此处 logger 可能还没 set_boxed_logger，用 println 保证可见
        println!(
            "[SystemLogger] 日志轮转：删除 {} 个超期 + {} 个超量，释放 {:.1} MB",
            removed,
            removed_extra,
            freed as f64 / 1024.0 / 1024.0
        );
    }
}

/// `tracing` 事件的文件 writer：每次写入都开/追加，避免跨线程共享 `File` 句柄。
///
/// 每条日志一次 `OpenOptions::append` 的代价在日志量级下可忽略，换来的是无需锁、
/// 与 `SystemLogger` 各写各的也不会互相截断（append 语义下内核保证原子追加）。
#[derive(Clone)]
struct TracingFileWriter {
    path: PathBuf,
}

impl std::io::Write for TracingFileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        f.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log for SystemLogger {
    fn enabled(&self, _metadata: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        let now = chrono::Local::now();
        let level_str = match record.level() {
            Level::Error => "ERROR",
            Level::Warn => "WARN ",
            Level::Info => "INFO ",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        };

        let msg = format!(
            "[{}] [{}] {}\n",
            now.format("%Y-%m-%d %H:%M:%S%.3f"),
            level_str,
            record.args()
        );

        // 输出到控制台
        print!("{}", msg);

        // 写入文件
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(msg.as_bytes());
            let _ = file.flush();
        }
    }

    fn flush(&self) {
        if let Ok(mut file) = self.file.lock() {
            let _ = file.flush();
        }
    }
}

#[cfg(test)]
mod log_rotation_tests {
    //! 应用日志轮转（2026-12-03 实测：`logs/` 原本零清理，堆到 299MB / 111 文件）。
    use super::*;
    use std::time::{Duration, SystemTime};

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "syslog_{}_{}_{}",
            tag,
            std::process::id(),
            SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = fs::create_dir_all(&d);
        d
    }

    fn write_aged(dir: &Path, name: &str, days: u64) {
        let p = dir.join(name);
        fs::write(&p, vec![b'x'; 512]).unwrap();
        let old = SystemTime::now() - Duration::from_secs(days * 86400);
        let f = fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(old).unwrap();
    }

    #[test]
    fn removes_logs_older_than_keep_days() {
        let dir = tmp_dir("old");
        write_aged(&dir, "supertool-2026-06-01.log", 90);
        write_aged(&dir, "supertool-recent.log", 5);

        rotate_old_logs(&dir, 30, 60);

        assert!(!dir.join("supertool-2026-06-01.log").exists(), "超 30 天的应删除");
        assert!(dir.join("supertool-recent.log").exists(), "保留期内不得删");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_max_file_count() {
        let dir = tmp_dir("count");
        for i in 0..10 {
            write_aged(&dir, &format!("supertool-{}.log", i), 60 - i as u64);
        }
        rotate_old_logs(&dir, 3650, 5);

        let n = fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).count();
        assert_eq!(n, 5, "不得超过上限");
        assert!(dir.join("supertool-9.log").exists(), "最新应保留");
        assert!(!dir.join("supertool-0.log").exists(), "最旧应删除");
        let _ = fs::remove_dir_all(&dir);
    }

    /// 非 .log 文件绝不能删（目录里可能有其他数据）。
    #[test]
    fn never_touches_non_log_files() {
        let dir = tmp_dir("other");
        write_aged(&dir, "important.json", 999);
        fs::write(dir.join("notes.txt"), b"keep").unwrap();

        rotate_old_logs(&dir, 1, 0);

        assert!(dir.join("important.json").exists(), "非 .log 不得删除");
        assert!(dir.join("notes.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_dir_is_harmless() {
        rotate_old_logs(Path::new("/nonexistent/dir/xyz"), 30, 60);
    }

    #[test]
    fn keeps_all_within_limits() {
        let dir = tmp_dir("keep");
        for i in 0..3 {
            write_aged(&dir, &format!("supertool-{}.log", i), 1);
        }
        rotate_old_logs(&dir, 30, 60);
        let n = fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).count();
        assert_eq!(n, 3, "限额内一个都不能删");
        let _ = fs::remove_dir_all(&dir);
    }
}
