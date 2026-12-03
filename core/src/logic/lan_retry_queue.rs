//! 局域网「待重发队列」的**纯逻辑**（不依赖网络，便于完整单测）。
//!
//! ## 解决的问题
//!
//! 2026-12-03 之前，文件/消息发送失败就只是失败：用户看到红框，需要手动点重试。
//! 而局域网里的失败大多是**短时**的（对方休眠唤醒、切 Wi-Fi、DHCP 换 IP、
//! 路由器短暂抖动）。这类失败只要过几秒重发就能成功，却要用户手动干预。
//!
//! 上一版加了「3 次重试、总约 6 秒」，覆盖不了：
//! - 对方午休合盖 20 分钟
//! - Wi-Fi 切换过程中断 30 秒
//!
//! 所以需要一个**持久队列**：失败的任务留在队列里，后台线程按退避策略持续重试，
//! 直到成功或明确不可恢复。
//!
//! ## 设计约束（都是踩过的坑）
//!
//! 1. **必须可去重**：同一个 fileId 反复入队只能保留一条（用户狂点重试不该产生 N 条）。
//! 2. **必须有上限**：无限入队 = 内存泄漏。超出上限时**丢弃最旧的**并记日志
//!    （而不是静默丢新的——用户最近的操作更重要）。
//! 3. **退避必须有上限**：不能指数增长到几小时（用户会以为永远发不出去）。
//! 4. **必须区分「可重试」与「永远失败」**：文件被删除这类重试一万次也没用，
//!    必须尽快失败并告知用户，而不是占着队列。
//! 5. **幂等**：同一个任务不会被两个线程同时处理（用 `in_flight` 标记）。
//!
//! ## 为什么抽成纯模块
//!
//! 队列的调度逻辑（何时重试、何时放弃、何时淘汰）最容易写错，又最难在集成测试里
//! 验证。抽成纯数据结构后可以精确构造时间轴做断言，不依赖真实网络。

use std::collections::VecDeque;

/// 队列里一个待重发的任务。
#[derive(Debug, Clone, PartialEq)]
pub struct PendingTask {
    /// 业务 ID（fileId 或 msgId），用于去重
    pub id: String,
    /// 任务种类（"file" / "message"）
    pub kind: String,
    /// 已尝试次数（含首次失败那次）
    pub attempts: u32,
    /// 下一次可以重试的**时刻**（Unix 毫秒）。用绝对时刻而不是"延迟"，
    /// 这样调用方可以按自己的节奏轮询，不必精确睡眠。
    pub next_attempt_at_ms: i64,
    /// 最后一次失败原因（用于最终告知用户）
    pub last_error: String,
    /// 是否正在被某个线程处理（防并发重复处理）
    pub in_flight: bool,
}

/// 队列配置。
#[derive(Debug, Clone)]
pub struct QueueConfig {
    /// 最多保留多少个待重发任务
    pub max_tasks: usize,
    /// 最大重试次数（超过则放弃）
    pub max_attempts: u32,
    /// 首次退避（毫秒）
    pub base_delay_ms: u64,
    /// 退避上限（毫秒）——避免指数增长到不可接受的等待
    pub max_delay_ms: u64,
}

impl Default for QueueConfig {
    fn default() -> Self {
        Self {
            // 200 个任务足够覆盖「一次拖很多文件 + 短暂断网」
            max_tasks: 200,
            // 12 次 × 上限 30s ≈ 最长覆盖约 5 分钟断网；
            // 再长说明对方确实不在了，继续排队只是占内存
            max_attempts: 12,
            base_delay_ms: 1_000,
            // 上限 30 秒：再长用户会以为永远发不出去
            max_delay_ms: 30_000,
        }
    }
}

/// 计算第 `attempts` 次失败后的退避时长（毫秒）。
///
/// 指数退避但**封顶**：1s, 2s, 4s, 8s, 16s, 30s, 30s, ...
/// 封顶的原因：局域网故障恢复通常是秒级，退避到分钟级毫无意义。
pub fn backoff_delay_ms(attempts: u32, cfg: &QueueConfig) -> u64 {
    if attempts == 0 {
        return 0;
    }
    // 用 saturating 移位防止 attempts 很大时溢出
    let shift = (attempts - 1).min(16);
    let raw = cfg.base_delay_ms.saturating_mul(1u64 << shift);
    raw.min(cfg.max_delay_ms)
}

/// 待重发队列。
#[derive(Debug, Default)]
pub struct RetryQueue {
    tasks: VecDeque<PendingTask>,
    /// 因队列满而被淘汰的任务数（用于上报，不静默）
    pub dropped: u64,
    /// 因超过最大重试次数而放弃的任务数
    pub given_up: u64,
}

impl RetryQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.tasks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// 入队（按 id 去重）。
    ///
    /// 已存在同 id 任务时：**更新它的错误原因并重置退避**，不新增一条。
    /// 这正是「用户点重试」应该有的语义——立即再试一次，而不是排到队尾。
    pub fn enqueue(
        &mut self,
        id: &str,
        kind: &str,
        error: &str,
        now_ms: i64,
        cfg: &QueueConfig,
    ) -> EnqueueOutcome {
        // 去重：已有则重置（用户主动重试 / 首次失败后再次失败）
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.last_error = error.to_string();
            t.next_attempt_at_ms = now_ms + cfg.base_delay_ms as i64;
            t.in_flight = false;
            return EnqueueOutcome::Updated;
        }

        // 队列满 → 淘汰最旧的（用户最近的操作更重要）
        if self.tasks.len() >= cfg.max_tasks {
            if let Some(old) = self.tasks.pop_front() {
                self.dropped += 1;
                log::warn!(
                    "[LAN Queue] 队列已满（{}），淘汰最旧任务 {}（{}）",
                    cfg.max_tasks, old.id, old.last_error
                );
            }
        }

        self.tasks.push_back(PendingTask {
            id: id.to_string(),
            kind: kind.to_string(),
            attempts: 1,
            next_attempt_at_ms: now_ms + cfg.base_delay_ms as i64,
            last_error: error.to_string(),
            in_flight: false,
        });
        EnqueueOutcome::Added
    }

    /// 取出「现在可以重试」的任务并把它们标记为 in_flight。
    ///
    /// 返回的 id 列表由调用方去实际执行；执行完必须调用 `finish_*` 回报结果，
    /// 否则任务会永远卡在 in_flight。
    pub fn take_ready(&mut self, now_ms: i64, max_batch: usize) -> Vec<PendingTask> {
        let mut out = Vec::new();
        for t in self.tasks.iter_mut() {
            if out.len() >= max_batch {
                break;
            }
            if t.in_flight {
                continue;
            }
            if t.next_attempt_at_ms > now_ms {
                continue;
            }
            t.in_flight = true;
            out.push(t.clone());
        }
        out
    }

    /// 重试成功 → 从队列移除。
    pub fn finish_success(&mut self, id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.id != id);
        self.tasks.len() != before
    }

    /// 重试失败 → 增加次数、重新计算退避；超过上限则放弃。
    ///
    /// 返回 `true` 表示「已放弃」（调用方应告知用户最终失败）。
    pub fn finish_failure(
        &mut self,
        id: &str,
        error: &str,
        now_ms: i64,
        cfg: &QueueConfig,
    ) -> FinishFailureOutcome {
        let Some(pos) = self.tasks.iter().position(|t| t.id == id) else {
            return FinishFailureOutcome::NotFound;
        };

        let attempts = self.tasks[pos].attempts;
        if attempts >= cfg.max_attempts {
            self.tasks.remove(pos);
            self.given_up += 1;
            return FinishFailureOutcome::GivenUp {
                attempts,
                last_error: error.to_string(),
            };
        }

        let new_attempts = attempts + 1;
        let delay = backoff_delay_ms(new_attempts, cfg);
        let t = &mut self.tasks[pos];
        t.attempts = new_attempts;
        t.last_error = error.to_string();
        t.in_flight = false;
        t.next_attempt_at_ms = now_ms + delay as i64;

        FinishFailureOutcome::RetryScheduled {
            attempts: new_attempts,
            delay_ms: delay,
        }
    }

    /// 放弃某个任务（例如文件已被删除，重试无意义）。
    pub fn abandon(&mut self, id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.id != id);
        if self.tasks.len() != before {
            self.given_up += 1;
            true
        } else {
            false
        }
    }

    /// 服务停止时清空（避免重启后重发陈年任务）。
    pub fn clear(&mut self) {
        self.tasks.clear();
    }

    /// 快照（供界面展示「还有 N 个待重发」）。
    pub fn snapshot(&self) -> Vec<PendingTask> {
        self.tasks.iter().cloned().collect()
    }
}

#[derive(Debug, PartialEq)]
pub enum EnqueueOutcome {
    Added,
    Updated,
}

#[derive(Debug, PartialEq)]
pub enum FinishFailureOutcome {
    /// 已安排下一次重试
    RetryScheduled { attempts: u32, delay_ms: u64 },
    /// 超过最大次数，已放弃
    GivenUp { attempts: u32, last_error: String },
    /// 队列里没这个任务（可能已被移除）
    NotFound,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> QueueConfig {
        QueueConfig {
            max_tasks: 3,
            max_attempts: 4,
            base_delay_ms: 1_000,
            max_delay_ms: 8_000,
        }
    }

    #[test]
    fn backoff_grows_then_caps() {
        let c = cfg();
        assert_eq!(backoff_delay_ms(0, &c), 0);
        assert_eq!(backoff_delay_ms(1, &c), 1_000);
        assert_eq!(backoff_delay_ms(2, &c), 2_000);
        assert_eq!(backoff_delay_ms(3, &c), 4_000);
        assert_eq!(backoff_delay_ms(4, &c), 8_000); // 封顶
        assert_eq!(backoff_delay_ms(50, &c), 8_000, "极大次数不能溢出/超过上限");
    }

    #[test]
    fn enqueue_dedups_by_id() {
        let mut q = RetryQueue::new();
        let c = cfg();
        assert_eq!(q.enqueue("f1", "file", "e1", 0, &c), EnqueueOutcome::Added);
        assert_eq!(q.enqueue("f1", "file", "e2", 0, &c), EnqueueOutcome::Updated);
        assert_eq!(q.len(), 1, "同 id 不应重复入队");
        // 错误原因应被更新
        assert_eq!(q.snapshot()[0].last_error, "e2");
    }

    #[test]
    fn enqueue_evicts_oldest_when_full() {
        let mut q = RetryQueue::new();
        let c = cfg();
        for i in 0..5 {
            q.enqueue(&format!("f{}", i), "file", "e", 0, &c);
        }
        assert_eq!(q.len(), 3, "不得超过 max_tasks");
        assert_eq!(q.dropped, 2, "应记录淘汰数，不静默");
        // 保留的是最新的 3 个
        let ids: Vec<String> = q.snapshot().into_iter().map(|t| t.id).collect();
        assert_eq!(ids, vec!["f2", "f3", "f4"]);
    }

    #[test]
    fn take_ready_respects_delay_and_in_flight() {
        let mut q = RetryQueue::new();
        let c = cfg();
        q.enqueue("f1", "file", "e", 0, &c);

        // 还没到时间 → 取不到
        assert!(q.take_ready(500, 10).is_empty(), "未到退避时间不应取出");
        // 到时 → 能取到
        let ready = q.take_ready(1_000, 10);
        assert_eq!(ready.len(), 1);
        // 已标记 in_flight → 再次取不到（防并发重复处理）
        assert!(q.take_ready(2_000, 10).is_empty(), "in_flight 任务不应被再次取出");
    }

    #[test]
    fn success_removes_task() {
        let mut q = RetryQueue::new();
        let c = cfg();
        q.enqueue("f1", "file", "e", 0, &c);
        let _ = q.take_ready(1_000, 10);
        assert!(q.finish_success("f1"));
        assert!(q.is_empty());
    }

    #[test]
    fn failure_schedules_next_then_gives_up() {
        let mut q = RetryQueue::new();
        let c = cfg(); // max_attempts = 4
        q.enqueue("f1", "file", "e0", 0, &c); // attempts = 1

        // 第 1 次失败 → 安排第 2 次
        let _ = q.take_ready(1_000, 10);
        let out = q.finish_failure("f1", "e1", 1_000, &c);
        assert_eq!(out, FinishFailureOutcome::RetryScheduled { attempts: 2, delay_ms: 2_000 });

        // 一路失败到超过上限
        let mut now = 3_000;
        let mut gave_up = false;
        for _ in 0..10 {
            let ready = q.take_ready(now, 10);
            if ready.is_empty() {
                now += 1_000;
                continue;
            }
            match q.finish_failure("f1", "still failing", now, &c) {
                FinishFailureOutcome::GivenUp { .. } => {
                    gave_up = true;
                    break;
                }
                FinishFailureOutcome::RetryScheduled { .. } => {
                    now += 10_000;
                }
                FinishFailureOutcome::NotFound => break,
            }
        }
        assert!(gave_up, "超过 max_attempts 必须放弃");
        assert!(q.is_empty());
        assert_eq!(q.given_up, 1);
    }

    #[test]
    fn abandon_removes_without_retry() {
        let mut q = RetryQueue::new();
        let c = cfg();
        q.enqueue("f1", "file", "e", 0, &c);
        assert!(q.abandon("f1"));
        assert!(q.is_empty());
        assert_eq!(q.given_up, 1);
    }

    #[test]
    fn take_ready_batches_respect_max() {
        let mut q = RetryQueue::new();
        let c = QueueConfig { max_tasks: 10, ..cfg() };
        for i in 0..5 {
            q.enqueue(&format!("f{}", i), "file", "e", 0, &c);
        }
        let ready = q.take_ready(10_000, 2);
        assert_eq!(ready.len(), 2, "单批不得超过 max_batch");
    }

    /// 队列清空后不应残留 in_flight 状态影响后续。
    #[test]
    fn clear_resets_state() {
        let mut q = RetryQueue::new();
        let c = cfg();
        q.enqueue("f1", "file", "e", 0, &c);
        let _ = q.take_ready(1_000, 10);
        q.clear();
        assert!(q.is_empty());
        // 重新入队应能正常工作
        q.enqueue("f2", "file", "e", 0, &c);
        assert_eq!(q.len(), 1);
    }
}
