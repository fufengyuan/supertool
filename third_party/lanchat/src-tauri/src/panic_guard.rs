//! 进程级 panic 落盘守卫（2026-12-07 新增）。
//!
//! ## 为什么需要
//!
//! 原版 lanchat 是**独立进程**：任一后台线程 panic，整个进程退出，
//! 用户和开发者都能立刻看到「崩了」，问题当天就会被发现。
//!
//! 移植进 SuperTool 之后结构变了：
//!   - 网络/存储/托盘都在 SuperTool 同一个进程里；
//!   - 超级用户下 Tauri 还额外套了一层 `catch_unwind`，panic 甚至不会退进程；
//!   - 结果是**单个后台线程 panic 只表现为「某个功能悄悄失效」**——
//!     不再广播、接收线程死亡、消息不再入库，但应用看起来一切正常。
//!     这正是「原版没问题、移植后一堆问题」的结构性原因之一。
//!
//! ## 做了什么
//!
//! 安装一个链式 panic hook（保留原 hook，不吞掉默认输出）：
//! 注意：lanchat crate 没有 log 依赖，这里只写本地文件 + stderr，不引入新依赖。
//!   1. 把 `时间 + 线程名 + 位置 + 消息` 追加到 `<数据目录>/lanchat-panic.log`；
//!   2. 同时打到 stderr（打包后的 .app 里随 stdout/stderr 进入系统日志）；
//!   3. 之后仍调用原 hook，保证 stderr / 崩溃上报行为不变。
//!
//! 只做记录，不做恢复。恢复靠各后台循环自己处理（见 network 的 UDP 监听重试）。

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

static PANIC_LOG: OnceLock<PathBuf> = OnceLock::new();

/// 安装守卫并指定落盘路径。重复调用只生效一次。
pub fn install(path: PathBuf) {
    let _ = PANIC_LOG.set(path.clone());
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
                .unwrap_or_else(|| "<unknown>".to_string());
            let thread = std::thread::current()
                .name()
                .unwrap_or("<unnamed>")
                .to_string();
            let message = payload_message(info);
            record(
                "panic",
                &format!("thread={thread} location={location} message={message}"),
            );
            default_hook(info);
        }));
    });
}

/// 追加一条记录（panic 与任务重建共用）。失败静默。
pub fn record(kind: &str, body: &str) {
    let line = format!("[{}] {kind} {body}", chrono::Utc::now().to_rfc3339());
    eprintln!("[lanchat-{kind}] {body}");
    if let Some(path) = PANIC_LOG.get() {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn payload_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    if let Some(text) = info.payload().downcast_ref::<&str>() {
        return (*text).to_string();
    }
    if let Some(text) = info.payload().downcast_ref::<String>() {
        return text.clone();
    }
    "<non-string panic payload>".to_string()
}
