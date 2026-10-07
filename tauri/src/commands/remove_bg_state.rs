//! 抠图任务的取消状态。
//!
//! # 为什么单独一个模块
//!
//! 取消需要跨调用共享状态（前端调 `remove_bg_cancel`，而任务跑在另一个
//! 异步任务里），且必须**安全地处理"没有任务在跑"**的情况。
//! 放在 `image.rs` 里会让那个文件混进并发细节；独立出来也便于单测。
//!
//! # 设计
//!
//! - 同一时刻只允许一个抠图任务（界面上是单张处理；批量场景会串行调用）。
//!   因此用一个全局 `Arc<AtomicBool>` 就够，不需要 map。
//! - 用 `Arc` 而非裸 static：任务持有自己的 clone，任务结束（含 panic）
//!   时 `Guard` 的 Drop 会把全局槽位置空，不会把"已取消"状态泄漏给下一次任务。
//!
//! # ⚠️ 重要：取消必须在每次任务开始时重置
//!
//! 如果只在取消时置位、从不复位，那么用户取消一次之后**后续所有任务都会
//! 立刻被取消**（表现为"点了没反应"）。`register()` 里做了重置。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// 当前任务的取消标志。`None` 表示没有任务在跑。
static CURRENT: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    CURRENT.get_or_init(|| Mutex::new(None))
}

/// 已注册任务持有的句柄（可查询取消状态）。
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// 是否已被请求取消。
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// 注册一个新任务并返回其取消句柄。
///
/// **会先清掉上一个任务的标志**（若有残留）：保证新任务从"未取消"开始，
/// 不会因为上次的取消请求而立即终止。
pub fn register() -> CancelToken {
    let flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = slot().lock() {
        *guard = Some(flag.clone());
    }
    CancelToken(flag)
}

/// 请求取消当前任务。返回是否确实有任务被取消。
pub fn cancel_current() -> bool {
    match slot().lock() {
        Ok(guard) => match guard.as_ref() {
            Some(flag) => {
                flag.store(true, Ordering::SeqCst);
                true
            }
            None => false, // 没有任务在跑：前端可据此安静忽略
        },
        Err(_) => false,
    }
}

/// 任务结束时的清理卫兵（`Drop` 时注销全局槽位）。
///
/// 用 `Drop` 而不是让调用方手动清理：任务可能通过多条路径结束
/// （成功 / 各种 `?` 提前返回 / panic），漏掉任何一条都会让槽位一直指向
/// 一个已死任务，后续 `cancel_current()` 就会返回 `true` 却什么都没取消。
pub struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        if let Ok(mut guard) = slot().lock() {
            *guard = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 这些测试会共享同一个全局槽位，故串行执行。
    // 用 `serial_test` 需要引依赖；这里改用互斥锁手工串行 —— 少一个依赖。
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn register_starts_uncancelled() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let token = register();
        assert!(!token.is_cancelled(), "新注册的任务必须是未取消状态");
        drop(Guard);
    }

    #[test]
    fn cancel_marks_current_task() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let token = register();
        assert!(cancel_current(), "有任务时应返回 true");
        assert!(token.is_cancelled(), "取消后 token 应可见");
        drop(Guard);
    }

    #[test]
    fn cancel_without_task_returns_false() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // 确保没有任务
        drop(Guard);
        assert!(!cancel_current(), "无任务时应返回 false，前端据此安静忽略");
    }

    /// **关键回归**：取消一次之后，新任务不能被上一次的取消状态影响。
    ///
    /// 若 `register` 忘了重置标志，用户取消一次后所有后续任务都会
    /// 立刻被取消（表现为"点了没反应"）—— 这是一个很容易漏的 bug。
    #[test]
    fn new_task_after_cancel_starts_fresh() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // 第一个任务被取消
        let first = register();
        cancel_current();
        assert!(first.is_cancelled());
        drop(Guard); // 任务结束

        // 第二个任务必须从零开始
        let second = register();
        assert!(
            !second.is_cancelled(),
            "新任务不能继承上一次的取消状态（否则取消一次后功能就废了）"
        );
        drop(Guard);
    }

    #[test]
    fn guard_clears_slot_on_drop() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _token = register();
        drop(Guard);
        assert!(!cancel_current(), "Guard Drop 后不应再有'当前任务'");
    }

    #[test]
    fn guard_drop_is_idempotent() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _token = register();
        drop(Guard);
        drop(Guard); // 第二次不应 panic（可能发生在嵌套作用域）
        assert!(!cancel_current());
    }
}
