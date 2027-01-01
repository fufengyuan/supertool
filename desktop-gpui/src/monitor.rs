//! 主机监视（对齐 MyXterm MON-001 / 状态栏指标）：只读采样、真实解析、不伪造。
//!
//! 通过一条可复用的 SSH alias 连接每 2 秒执行一条只读命令，解析 `/proc` 与 `df`
//! 输出，供侧边 Monitor 面板和底部状态栏展示 CPU / 内存 / 磁盘 / 网络。

use std::collections::VecDeque;

/// 只读监控命令：不含任何写操作；`ssh_guard` 仅拦高危模式，此命令可安全通过。
pub const MONITOR_COMMAND: &str = "echo __CPU__; head -n 1 /proc/stat; echo __LOAD__; cat /proc/loadavg; echo __MEM__; cat /proc/meminfo; echo __NET__; cat /proc/net/dev; echo __UP__; cat /proc/uptime; echo __DF__; df -P -k -l 2>/dev/null; echo __PS__; ps -eo pid,pcpu,pmem,comm --sort=-pcpu 2>/dev/null | head -n 10";

/// 历史点数（每 2 秒一个，约 2 分钟）
pub const HISTORY_POINTS: usize = 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub cpu_percent: f32,
    pub mem_percent: f32,
    pub command: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskUsage {
    pub mount: String,
    pub used_kb: u64,
    pub total_kb: u64,
    pub percent: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorSnapshot {
    pub cpu_percent: Option<f32>,
    pub load: Option<[f32; 3]>,
    pub mem_total: Option<u64>,
    pub mem_used: Option<u64>,
    pub swap_total: u64,
    pub swap_used: u64,
    pub uptime_secs: Option<u64>,
    pub disks: Vec<DiskUsage>,
    pub processes: Vec<ProcessInfo>,
    pub net_rx_bps: Option<f64>,
    pub net_tx_bps: Option<f64>,
    pub error: Option<String>,
}

impl MonitorSnapshot {
    pub fn mem_percent(&self) -> Option<f32> {
        match (self.mem_used, self.mem_total) {
            (Some(used), Some(total)) if total > 0 => Some(used as f32 / total as f32 * 100.0),
            _ => None,
        }
    }
    pub fn full_disk(&self) -> Option<&DiskUsage> {
        self.disks.iter().max_by_key(|d| d.percent)
    }
    pub fn has_values(&self) -> bool {
        self.cpu_percent.is_some()
            || self.mem_total.is_some()
            || !self.disks.is_empty()
            || self.uptime_secs.is_some()
    }
}

#[derive(Clone, Debug, Default)]
pub struct MonitorTracker {
    prev_cpu: Option<(u64, u64)>,
    /// (uptime_secs, rx_bytes, tx_bytes)
    prev_net: Option<(f64, u64, u64)>,
    pub snapshot: MonitorSnapshot,
    pub history: VecDeque<Option<f32>>,
}

impl MonitorTracker {
    pub fn reset(&mut self) {
        self.prev_cpu = None;
        self.prev_net = None;
        self.history.clear();
        let error = self.snapshot.error.take();
        self.snapshot = MonitorSnapshot { error, ..Default::default() };
    }

    pub fn set_error(&mut self, err: impl Into<String>) {
        self.snapshot.error = Some(err.into());
        self.snapshot.cpu_percent = None;
        self.prev_cpu = None;
        self.prev_net = None;
        self.push_history(None);
    }

    fn push_history(&mut self, v: Option<f32>) {
        self.history.push_back(v);
        while self.history.len() > HISTORY_POINTS {
            self.history.pop_front();
        }
    }

    /// 解析一次命令输出并更新快照；返回 false 表示输出不是可识别的监视结果（不覆盖旧值，记录错误）。
    pub fn apply(&mut self, output: &str) -> bool {
        let parsed = parse_monitor_output(output);
        if !parsed.valid {
            self.set_error("主机监视输出无法解析（主机可能不是 Linux）");
            return false;
        }
        let mut snap = MonitorSnapshot {
            error: None,
            load: parsed.load,
            mem_total: parsed.mem_total,
            mem_used: parsed.mem_used,
            swap_total: parsed.swap_total,
            swap_used: parsed.swap_used,
            uptime_secs: parsed.uptime_secs,
            disks: parsed.disks,
            processes: parsed.processes,
            ..Default::default()
        };
        if let (Some(cur), Some(prev)) = (parsed.cpu, self.prev_cpu) {
            let dt = cur.0.saturating_sub(prev.0);
            if dt > 0 {
                let di = cur.1.saturating_sub(prev.1).min(dt);
                snap.cpu_percent = Some(((dt - di) as f32 / dt as f32 * 100.0).clamp(0.0, 100.0));
            }
        }
        if let (Some(up), Some((prev_up, prev_rx, prev_tx)), Some((rx, tx))) =
            (parsed.uptime_secs_raw, self.prev_net, parsed.net_total)
        {
            let dt = up - prev_up;
            if dt > 0.05 {
                snap.net_rx_bps = Some(rx.saturating_sub(prev_rx) as f64 / dt);
                snap.net_tx_bps = Some(tx.saturating_sub(prev_tx) as f64 / dt);
            }
        }
        self.prev_cpu = parsed.cpu;
        if let (Some(up), Some((rx, tx))) = (parsed.uptime_secs_raw, parsed.net_total) {
            self.prev_net = Some((up, rx, tx));
        }
        self.push_history(snap.cpu_percent);
        self.snapshot = snap;
        true
    }
}

#[derive(Debug, Default, Clone)]
pub struct ParsedMonitor {
    pub valid: bool,
    pub cpu: Option<(u64, u64)>,
    pub load: Option<[f32; 3]>,
    pub mem_total: Option<u64>,
    pub mem_used: Option<u64>,
    pub swap_total: u64,
    pub swap_used: u64,
    pub uptime_secs: Option<u64>,
    pub uptime_secs_raw: Option<f64>,
    pub net_total: Option<(u64, u64)>,
    pub disks: Vec<DiskUsage>,
    pub processes: Vec<ProcessInfo>,
}

fn parse_cpu(line: &str) -> Option<(u64, u64)> {
    let rest = line.strip_prefix("cpu ")?;
    let vals: Vec<u64> = rest.split_whitespace().take(8).filter_map(|x| x.parse().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let total: u64 = vals.iter().copied().fold(0u64, u64::saturating_add);
    let idle = vals[3].saturating_add(vals.get(4).copied().unwrap_or(0));
    Some((total, idle))
}

fn parse_load(line: &str) -> Option<[f32; 3]> {
    let vals: Vec<f32> = line
        .split_whitespace()
        .take(3)
        .filter_map(|x| x.parse::<f32>().ok().filter(|v| v.is_finite()))
        .collect();
    if vals.len() == 3 { Some([vals[0], vals[1], vals[2]]) } else { None }
}

fn parse_meminfo(text: &str) -> (Option<u64>, Option<u64>, u64, u64) {
    let get = |key: &str| -> Option<u64> {
        text.lines().find_map(|l| {
            let rest = l.strip_prefix(key)?.strip_prefix(':')?;
            let n: u64 = rest.split_whitespace().next()?.parse().ok()?;
            Some(n.saturating_mul(1024))
        })
    };
    let total = get("MemTotal").filter(|v| *v > 0);
    let available = get("MemAvailable").or_else(|| {
        Some(
            get("MemFree")?
                .saturating_add(get("Buffers").unwrap_or(0))
                .saturating_add(get("Cached").unwrap_or(0))
                .saturating_add(get("SReclaimable").unwrap_or(0))
                .saturating_sub(get("Shmem").unwrap_or(0)),
        )
    });
    let used = total.zip(available).map(|(t, a)| t.saturating_sub(a));
    let swap_total = get("SwapTotal").unwrap_or(0);
    let swap_free = get("SwapFree").unwrap_or(swap_total);
    let swap_used = swap_total.saturating_sub(swap_free);
    (total, used, swap_total, swap_used)
}

fn parse_uptime(line: &str) -> Option<f64> {
    line.split_whitespace().next()?.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

fn parse_net_dev(text: &str) -> Option<(u64, u64)> {
    let mut rx = 0u64;
    let mut tx = 0u64;
    let mut found = false;
    for line in text.lines() {
        let Some((name, rest)) = line.rsplit_once(':') else { continue };
        let name = name.trim();
        if name.is_empty() || name == "lo" {
            continue;
        }
        let vals: Vec<u64> = rest.split_whitespace().take(9).filter_map(|x| x.parse().ok()).collect();
        if vals.len() == 9 {
            rx = rx.saturating_add(vals[0]);
            tx = tx.saturating_add(vals[8]);
            found = true;
        }
    }
    found.then_some((rx, tx))
}

pub fn parse_df(text: &str) -> Vec<DiskUsage> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        // Filesystem 1024-blocks Used Available Capacity Mounted-on
        if f.len() < 6 {
            continue;
        }
        let Ok(total) = f[1].parse::<u64>() else { continue };
        let Ok(used) = f[2].parse::<u64>() else { continue };
        if total == 0 {
            continue;
        }
        let mount = f[5..].join(" ");
        // 过滤伪文件系统挂载点，只保留有意义的磁盘/挂载（根目录始终保留）
        if mount != "/"
            && (mount.starts_with("/proc")
                || mount.starts_with("/sys")
                || mount.starts_with("/dev")
                || mount.starts_with("/run")
                || mount.starts_with("/snap"))
        {
            continue;
        }
        let percent = f[4].trim_end_matches('%').parse::<u8>().unwrap_or_else(|_| {
            ((used as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8
        });
        out.push(DiskUsage { mount, used_kb: used, total_kb: total, percent });
    }
    out.sort_by(|a, b| b.percent.cmp(&a.percent).then_with(|| a.mount.cmp(&b.mount)));
    out.truncate(6);
    out
}

pub fn parse_ps(text: &str) -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 4 {
            continue;
        }
        let Ok(pid) = f[0].parse::<u32>() else { continue };
        let Ok(cpu) = f[1].parse::<f32>() else { continue };
        let Ok(mem) = f[2].parse::<f32>() else { continue };
        if !cpu.is_finite() || !mem.is_finite() {
            continue;
        }
        out.push(ProcessInfo {
            pid,
            cpu_percent: cpu,
            mem_percent: mem,
            command: f[3..].join(" "),
        });
    }
    out.truncate(8);
    out
}

pub fn parse_monitor_output(output: &str) -> ParsedMonitor {
    let mut parsed = ParsedMonitor::default();
    let mut section = "";
    let mut cpu_line = String::new();
    let mut load_line = String::new();
    let mut mem_text = String::new();
    let mut net_text = String::new();
    let mut up_line = String::new();
    let mut df_text = String::new();
    let mut ps_text = String::new();
    let mut saw_marker = false;
    for line in output.lines() {
        match line.trim() {
            "__CPU__" => { section = "cpu"; saw_marker = true; continue; }
            "__LOAD__" => { section = "load"; saw_marker = true; continue; }
            "__MEM__" => { section = "mem"; saw_marker = true; continue; }
            "__NET__" => { section = "net"; saw_marker = true; continue; }
            "__UP__" => { section = "up"; saw_marker = true; continue; }
            "__DF__" => { section = "df"; saw_marker = true; continue; }
            "__PS__" => { section = "ps"; saw_marker = true; continue; }
            _ => {}
        }
        match section {
            "cpu" if cpu_line.is_empty() => cpu_line = line.to_string(),
            "load" if load_line.is_empty() => load_line = line.to_string(),
            "mem" => { mem_text.push_str(line); mem_text.push('\n'); }
            "net" => { net_text.push_str(line); net_text.push('\n'); }
            "up" if up_line.is_empty() => up_line = line.to_string(),
            "df" => { df_text.push_str(line); df_text.push('\n'); }
            "ps" => { ps_text.push_str(line); ps_text.push('\n'); }
            _ => {}
        }
    }
    if !saw_marker {
        return parsed;
    }
    parsed.cpu = parse_cpu(&cpu_line);
    parsed.load = parse_load(&load_line);
    let (mt, mu, st, su) = parse_meminfo(&mem_text);
    parsed.mem_total = mt;
    parsed.mem_used = mu;
    parsed.swap_total = st;
    parsed.swap_used = su;
    parsed.uptime_secs_raw = parse_uptime(&up_line);
    parsed.uptime_secs = parsed.uptime_secs_raw.map(|u| u as u64);
    parsed.net_total = parse_net_dev(&net_text);
    parsed.disks = parse_df(&df_text);
    parsed.processes = parse_ps(&ps_text);
    parsed.valid = parsed.cpu.is_some() || parsed.mem_total.is_some();
    parsed
}

pub fn format_bytes(bytes: f64) -> String {
    let b = bytes.max(0.0);
    if b < 1024.0 {
        format!("{:.0} B", b)
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_rate(bps: f64) -> String {
    format!("{}/s", format_bytes(bps))
}

pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{} d {} h", days, hours)
    } else if hours > 0 {
        format!("{} h {} m", hours, mins)
    } else {
        format!("{} m", mins)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(cpu_line: &str, up: &str, rx: u64, tx: u64) -> String {
        format!(
            "__CPU__\n{cpu_line}\n__LOAD__\n0.12 0.34 0.56 1/200 999\n__MEM__\nMemTotal:       1000000 kB\nMemAvailable:    400000 kB\nSwapTotal:       200000 kB\nSwapFree:        150000 kB\n__NET__\nInter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo: 999999 1 0 0 0 0 0 0 999999 1 0 0 0 0 0 0\n  eth0: {rx} 10 0 0 0 0 0 0 {tx} 10 0 0 0 0 0 0\n__UP__\n{up} 0.00\n__DF__\nFilesystem     1024-blocks      Used Available Capacity Mounted on\n/dev/vda1          100000     40000     60000      40% /\ntmpfs               10000         1      9999       1% /run\n/dev/vdb1          200000    160000     40000      80% /srv\n__PS__\n  PID %CPU %MEM COMMAND\n  101 12.5 3.1 java\n  202  4.0 1.2 nginx\n",
        )
    }

    #[test]
    fn parses_and_computes_rates_between_two_samples() {
        let mut t = MonitorTracker::default();
        assert!(t.apply(&sample("cpu  1000 0 0 1000 0 0 0 0 0 0", "100.00", 2000, 1500)));
        assert_eq!(t.snapshot.load, Some([0.12, 0.34, 0.56]));
        assert_eq!(t.snapshot.mem_total, Some(1_000_000 * 1024));
        assert!(t.snapshot.mem_percent().unwrap() > 59.0 && t.snapshot.mem_percent().unwrap() < 61.0);
        assert_eq!(t.snapshot.swap_used, 50_000 * 1024);
        assert_eq!(t.snapshot.disks.len(), 2, "伪文件系统 /run 被过滤");
        assert_eq!(t.snapshot.disks[0].mount, "/srv");
        assert_eq!(t.snapshot.disks[0].percent, 80);
        assert_eq!(t.snapshot.processes.len(), 2, "ps 头部跳过，解析进程");
        assert_eq!(t.snapshot.processes[0].pid, 101);
        assert_eq!(t.snapshot.processes[0].command, "java");
        assert!(t.snapshot.cpu_percent.is_none(), "首次采样无对比值");

        // 4 秒后：总量 2000→2400（+400），空闲 1000→1100（+100）→ 75% busy；网卡 +400/+200 字节
        let text = sample("cpu  1200 100 0 1100 0 0 0 0 0 0", "104.00", 2400, 1700);
        assert!(t.apply(&text), "second sample");
        let cpu = t.snapshot.cpu_percent.expect("cpu percent");
        assert!((cpu - 75.0).abs() < 0.01, "cpu={}", cpu);
        assert!((t.snapshot.net_rx_bps.unwrap() - 100.0).abs() < 0.01);
        assert!((t.snapshot.net_tx_bps.unwrap() - 50.0).abs() < 0.01);
        assert_eq!(t.history.len(), 2);
    }

    #[test]
    fn invalid_output_sets_error_and_clears_rates() {
        let mut t = MonitorTracker::default();
        assert!(!t.apply("some device banner\nnot monitor output"));
        assert!(t.snapshot.error.is_some());
        assert!(t.snapshot.cpu_percent.is_none());
        assert!(t.snapshot.error.as_deref().unwrap().contains("无法解析"));
    }

    #[test]
    fn formats_sizes_rates_and_uptime() {
        assert_eq!(format_bytes(512.0), "512 B");
        assert_eq!(format_bytes(2048.0), "2.0 KB");
        assert_eq!(format_rate(1024.0 * 1024.0), "1.0 MB/s");
        assert_eq!(format_uptime(42 * 86400 + 19 * 3600), "42 d 19 h");
    }
}
