use serde::Serialize;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};

/// JSON 模式开关：全局 `--json` 或命令级 `-j` 任一开启时置位。
/// 控制 print_error/print_success 的输出格式（错误/成功 envelope 化）。
static JSON_MODE: AtomicBool = AtomicBool::new(false);

/// 业务错误码规范（对应进程 exit code）
pub const EXIT_OK: i32 = 0;
pub const EXIT_BUSINESS: i32 = 1; // 业务错误（默认）
pub const EXIT_USAGE: i32 = 2;    // 参数错误（clap 自动处理）
pub const EXIT_UNAUTHORIZED: i32 = 3; // 需审批 / 未授权
pub const EXIT_CONNECT: i32 = 4;  // 连接失败
pub const EXIT_DANGEROUS: i32 = 5; // 高危命令拦截

pub fn set_json_mode(on: bool) {
    JSON_MODE.store(on, Ordering::Relaxed);
}

pub fn is_json_mode() -> bool {
    JSON_MODE.load(Ordering::Relaxed)
}

/// 构造带错误码的 anyhow::Error，消息带 `[E{n}]` 前缀供 main 解析 exit code。
/// 新代码统一用本函数抛业务错误，旧 bail! 消息缺省为 EXIT_BUSINESS。
pub fn fail(code: i32, msg: impl Into<String>) -> anyhow::Error {
    anyhow::anyhow!("[E{}] {}", code, msg.into())
}

/// 从错误消息解析 exit code（识别 `[E{n}]` 前缀，缺省业务错误）
pub fn exit_code_for(err: &anyhow::Error) -> i32 {
    let msg = err.to_string();
    if let Some(rest) = msg.strip_prefix("[E") {
        if let Some(end) = rest.find(']') {
            if let Ok(n) = rest[..end].trim().parse::<i32>() {
                return n;
            }
        }
    }
    // ★ 连接失败要归到 EXIT_CONNECT(4) —— `main.rs` 的注释一直承诺
    //   「4=连接失败」，但 **EXIT_CONNECT 此前从未被任何代码使用**：
    //   core 的 SSH/TCP 失败一路以普通 `Err(String)` 上抛，
    //   于是全部落到缺省的 EXIT_BUSINESS(1)。
    //
    //   实测：`stool server exec <不可达主机> 'echo hi'`
    //       ✗ 重连失败: TCP 连接失败: Operation timed out (os error 60)
    //       rc=1        ← 与"参数写错""数据不存在"完全同码
    //
    //   后果：CI 与 AI Agent **无法区分"网络抖动、重试可能就好"
    //   和"业务错误、重试也没用"** —— 而这正是这套分类存在的意义。
    //
    //   为什么收口在这里而不是改 core：退出码是 **CLI 的概念**，
    //   core 不该知道它（GUI/Web 复用同一批 core 函数）。
    //   这里是错误→exit code 的唯一映射点（见 `main.rs::run`）。
    if is_connection_failure(&msg) {
        return EXIT_CONNECT;
    }
    EXIT_BUSINESS
}

/// 判定错误消息是否为**连接层失败**。
///
/// 刻意保守：只认明确的连接语义词，避免把业务错误误判成可重试。
/// 误判成 4 会让 CI 无脑重试；误判成 1 只是丢掉一个优化机会 ——
/// 所以宁可漏判（保持 EXIT_BUSINESS）也不扩大匹配面。
fn is_connection_failure(msg: &str) -> bool {
    const MARKERS: &[&str] = &[
        "TCP 连接失败",
        "SSH 连接失败",
        "连接超时",
        "Connection refused",
        "connection refused",
        "Operation timed out",
        "timed out",
        "No route to host",
        "Host key verification failed",
        "Unable to connect",
        "无法连接",
        "连接失败",
        "认证失败", // SSH 认证失败也属连接层，脚本需要与业务错误区分
    ];
    MARKERS.iter().any(|m| msg.contains(m))
}

/// 剥离错误码前缀（`[E5] xxx` → `xxx`），用于面向用户的错误展示
pub fn strip_error_code_prefix(msg: &str) -> &str {
    if let Some(rest) = msg.strip_prefix("[E") {
        if let Some(end) = rest.find(']') {
            return rest[end + 1..].trim_start();
        }
    }
    msg
}

/// 打印 JSON 结果（envelope：`{"ok": true, "data": ...}`，pretty）
pub fn print_json<T: Serialize>(data: &T) {
    let out = serde_json::to_string_pretty(&json!({"ok": true, "data": data}))
        .unwrap_or_else(|_| "{}".into());
    println!("{}", out);
}

/// 打印紧凑 JSON envelope（AI token 效率，单行）
pub fn print_compact_json<T: Serialize>(data: &T) {
    let out = serde_json::to_string(&json!({"ok": true, "data": data}))
        .unwrap_or_else(|_| "{}".into());
    println!("{}", out);
}

/// 打印裸 JSON（不包 envelope）—— 仅供命令内部组合时使用，正常输出请用 print_json
#[allow(dead_code)]
pub fn print_raw_json<T: Serialize>(data: &T) {
    println!(
        "{}",
        serde_json::to_string_pretty(data).unwrap_or_default()
    );
}

pub fn print_error(msg: &str) {
    if is_json_mode() {
        eprintln!(
            "{}",
            serde_json::to_string(&json!({"ok": false, "error": {"message": msg}}))
                .unwrap_or_default()
        );
    } else {
        eprintln!("\x1b[31m✗\x1b[0m {}", msg);
    }
}

/// JSON 模式下的结构化错误输出（含 exit code），由 main 统一调用
pub fn print_error_json(code: i32, msg: &str) {
    eprintln!(
        "{}",
        serde_json::to_string(&json!({"ok": false, "error": {"code": code, "message": msg}}))
            .unwrap_or_default()
    );
}

pub fn print_success(msg: &str) {
    if is_json_mode() {
        println!(
            "{}",
            serde_json::to_string(&json!({"ok": true, "data": {"message": msg}})).unwrap_or_default()
        );
    } else {
        println!("\x1b[32m✓\x1b[0m {}", msg);
    }
}

#[cfg(test)]
mod exit_code_classification_tests {
    //! 退出码分类必须**可用且保守**。
    //!
    //! ## 背景（2026-10-15）
    //!
    //! `main.rs` 的注释一直承诺「4=连接失败」，但 `EXIT_CONNECT`
    //! **从未被任何代码使用**：core 的 SSH/TCP 失败以普通 `Err(String)`
    //! 上抛，全部落到缺省的 `EXIT_BUSINESS(1)`。实测
    //!
    //!     $ stool server exec <不可达主机> 'echo hi'
    //!     ✗ 重连失败: TCP 连接失败: Operation timed out (os error 60)
    //!     rc=1     ← 与"参数写错""数据不存在"完全同码
    //!
    //! CI / AI Agent 因此无法区分"网络抖动、重试可能就好"和
    //! "业务错误、重试也没用" —— 正是这套分类存在的意义。
    //!
    //! ## 误判方向的取舍（测试要锁住）
    //!
    //! 误判成 4 → CI 无脑重试；误判成 1 → 只是丢掉一次优化机会。
    //! 所以**宁可漏判**：只认明确的连接语义词。

    use super::*;

    fn err(msg: &str) -> anyhow::Error {
        anyhow::anyhow!(msg.to_string())
    }

    #[test]
    fn connection_failures_map_to_exit_connect() {
        for m in [
            "重连失败: TCP 连接失败: Operation timed out (os error 60)",
            "SSH 连接失败: unable to authenticate",
            "Connection refused (os error 61)",
            "No route to host",
            "Host key verification failed.",
        ] {
            assert_eq!(
                exit_code_for(&err(m)),
                EXIT_CONNECT,
                "连接层失败应归到 EXIT_CONNECT(4)：{m:?}"
            );
        }
    }

    /// ★ 反向：业务错误**不得**被误判成可重试的连接失败。
    #[test]
    fn business_errors_stay_exit_business() {
        for m in [
            "服务器未连接", // 无连接池条目（CLI 无状态），不是网络故障
            "missing field `color`",
            "任务不存在",
            "period 必须是 1~600 之间的秒数（收到 0）",
            "[E1] 数据库里查不到这个 id",
        ] {
            // 我第一版在这里写了 `if m.starts_with("[E1]") {1} else {1}`
            // —— 两个分支相同的无意义表达式，已删；断言本身就是 EXIT_BUSINESS。
            assert_eq!(
                exit_code_for(&err(m)),
                EXIT_BUSINESS,
                "业务错误必须保持 EXIT_BUSINESS(1)，否则 CI 会对注定失败的操作用脑重试：{m:?}"
            );
        }
    }

    /// 显式 `[En]` 前缀优先级最高（不被分类器覆盖）。
    #[test]
    fn explicit_prefix_wins() {
        // 即便文本里含"连接失败"，显式标了 3 就必须是 3
        assert_eq!(
            exit_code_for(&err("[E3] 连接失败但需要审批")),
            EXIT_UNAUTHORIZED,
            "显式 [En] 必须优先于启发式分类"
        );
        assert_eq!(exit_code_for(&err("[E5] rm -rf 被拦截")), EXIT_DANGEROUS);
    }

    /// 分类必须真的生效 —— 若 `EXIT_CONNECT` 仍无人使用，就是本缺陷复发。
    #[test]
    fn exit_connect_is_reachable() {
        assert_eq!(
            exit_code_for(&err("TCP 连接失败: timeout")),
            EXIT_CONNECT,
            "EXIT_CONNECT 必须可达（此前它定义了却从未被使用）"
        );
    }
}
