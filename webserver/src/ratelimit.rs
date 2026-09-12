//! 内存滑动窗口限流器（登录/注册防暴力破解）
//!
//! 设计目标：
//! - 零重依赖：只用 `std::sync::Mutex<HashMap>` + `Instant`，不引入 tower_governor。
//! - 按 key（IP 或 IP+用户名）计数，超过阈值返回 429。
//! - 定期清理过期 key，防内存泄漏（惰性清理 + 计数上限兜底）。
//!
//! 说明：登录成功不计入失败窗口（由调用方决定只对“失败”计数），
//! 这样正常用户不会因为频繁成功登录被误伤。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 单个 key 的窗口状态
#[derive(Debug, Clone)]
struct Window {
    /// 窗口起点
    start: Instant,
    /// 窗口内已计数次数
    count: u32,
}

/// 滑动窗口限流器
pub struct RateLimiter {
    /// 每个 key 的状态
    inner: Mutex<HashMap<String, Window>>,
    /// 窗口长度
    window: Duration,
    /// 窗口内最大次数
    max: u32,
    /// 清理触发的 map 大小阈值（超过则清理过期 key）
    cleanup_threshold: usize,
}

impl RateLimiter {
    /// 创建限流器：`window` 时间内最多 `max` 次。
    pub fn new(window: Duration, max: u32) -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            window,
            max,
            cleanup_threshold: 1024,
        }
    }

    /// 记录一次事件；若已超限返回 `false`（应拒绝），否则返回 `true`（放行）。
    ///
    /// 注意：只有“失败”类事件才应调用本方法，避免正常流量被计入。
    pub fn check_and_record(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut map = match self.inner.lock() {
            Ok(g) => g,
            // 锁中毒时保守拒绝（安全优先）
            Err(_) => return false,
        };

        // 惰性清理：map 过大时清理所有过期 key，防内存泄漏
        if map.len() >= self.cleanup_threshold {
            let window = self.window;
            map.retain(|_, w| now.duration_since(w.start) < window);
        }

        let entry = map.entry(key.to_string()).or_insert(Window {
            start: now,
            count: 0,
        });

        // 窗口过期 → 重置
        if now.duration_since(entry.start) >= self.window {
            entry.start = now;
            entry.count = 1;
            return true;
        }

        // 已达上限 → 拒绝（不再自增，避免数值溢出且语义清晰）
        if entry.count >= self.max {
            return false;
        }

        entry.count += 1;
        true
    }

    /// 只查询是否已超限，不记录（用于“前置拦截”）。
    pub fn is_limited(&self, key: &str) -> bool {
        let now = Instant::now();
        let map = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return true,
        };
        match map.get(key) {
            Some(w) => now.duration_since(w.start) < self.window && w.count >= self.max,
            None => false,
        }
    }

    /// 清除某 key 的计数（如登录成功后）。
    pub fn reset(&self, key: &str) {
        if let Ok(mut map) = self.inner.lock() {
            map.remove(key);
        }
    }

    /// 手动清理所有过期 key（可被后台任务周期调用）。
    pub fn cleanup(&self) {
        let now = Instant::now();
        let window = self.window;
        if let Ok(mut map) = self.inner.lock() {
            map.retain(|_, w| now.duration_since(w.start) < window);
        }
    }

    /// 当前跟踪的 key 数量（测试/监控用）。
    pub fn tracked_keys(&self) -> usize {
        self.inner.lock().map(|m| m.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_under_limit() {
        let rl = RateLimiter::new(Duration::from_secs(300), 10);
        for _ in 0..10 {
            assert!(rl.check_and_record("ip:1.1.1.1"));
        }
    }

    #[test]
    fn blocks_over_limit() {
        let rl = RateLimiter::new(Duration::from_secs(300), 3);
        assert!(rl.check_and_record("k"));
        assert!(rl.check_and_record("k"));
        assert!(rl.check_and_record("k"));
        assert!(!rl.check_and_record("k"));
        assert!(!rl.check_and_record("k"));
    }

    #[test]
    fn separate_keys_independent() {
        let rl = RateLimiter::new(Duration::from_secs(300), 2);
        assert!(rl.check_and_record("a"));
        assert!(rl.check_and_record("a"));
        // a 已满
        assert!(!rl.check_and_record("a"));
        // b 不受影响
        assert!(rl.check_and_record("b"));
    }

    #[test]
    fn window_expiry_resets() {
        let rl = RateLimiter::new(Duration::from_millis(30), 1);
        assert!(rl.check_and_record("k"));
        assert!(!rl.check_and_record("k"));
        std::thread::sleep(Duration::from_millis(50));
        // 窗口已过期，重新放行
        assert!(rl.check_and_record("k"));
    }

    #[test]
    fn is_limited_reflects_state() {
        let rl = RateLimiter::new(Duration::from_secs(300), 2);
        assert!(!rl.is_limited("k"));
        rl.check_and_record("k");
        assert!(!rl.is_limited("k"));
        rl.check_and_record("k");
        assert!(rl.is_limited("k"));
    }

    #[test]
    fn reset_clears_key() {
        let rl = RateLimiter::new(Duration::from_secs(300), 1);
        rl.check_and_record("k");
        assert!(rl.is_limited("k"));
        rl.reset("k");
        assert!(!rl.is_limited("k"));
    }

    #[test]
    fn cleanup_removes_expired() {
        let rl = RateLimiter::new(Duration::from_millis(20), 5);
        rl.check_and_record("a");
        rl.check_and_record("b");
        assert_eq!(rl.tracked_keys(), 2);
        std::thread::sleep(Duration::from_millis(40));
        rl.cleanup();
        assert_eq!(rl.tracked_keys(), 0);
    }
}
