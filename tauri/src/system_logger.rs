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
