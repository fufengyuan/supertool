//! CLI 不得**报成功却没做成** —— 尤其不能吞掉写操作的错误。
//!
//! ## 背景（2026-10-15）
//!
//! `todo clear` 原实现：
//!
//!     let count = completed.len();
//!     for t in &completed {
//!         let _ = runtime.core.delete_todo(id).await;   // ← 丢弃 Err
//!     }
//!     print_success(&format!("已清空 {} 个已完成任务", count));
//!
//! 先算好要删的数量，**丢弃每次删除的错误**，最后无条件报成功。
//! 于是删除全部失败时（库只读、DB 忙、锁库……）用户仍看到
//! 「✓ 已清空 N 个已完成任务」、退出码还是 0 —— 而任务一条都没少。
//!
//! 这是"报成功但没做成"里最危险的形态：**用户会基于这条确认继续操作**
//! （接着备份、或以为空间已释放）。实测确认修复后：
//!
//!     ✗ 仅删除 0/2 个已完成任务，2 个失败：…
//!     ✗ 清空已完成任务未全部成功（成功 0 / 失败 2）
//!     rc=1
//!
//! ## 本测试怎么锁

use std::fs;

fn todo_src() -> String {
    String::from_utf8_lossy(
        &fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/todo.rs"))
            .expect("读不到 cli/src/commands/todo.rs"),
    )
    .to_string()
}

/// `delete_todo` 的结果不得被 `let _ =` 丢弃（那是错误的静默吞没点）。
#[test]
fn delete_todo_result_is_not_discarded() {
    let s = todo_src();
    // ⚠️ 必须剥掉注释再判 —— 我的修复说明里就**引用了**
    //    `let _ = runtime.core.delete_todo(id).await;` 作为反例，
    //    第一版断言因此匹配到注释、误报失败。
    let code: String = s
        .lines()
        .map(|l| match l.find("//") {
            Some(i) => &l[..i],
            None => l,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !code.contains("let _ = runtime.core.delete_todo"),
        "`delete_todo` 的 Err 不得被丢弃 —— 否则删除失败时仍会报成功。\
         必须 match 并统计成功/失败数。"
    );
}

/// 必须如实汇报成功与失败的数量。
#[test]
fn clear_reports_actual_counts() {
    let s = todo_src();
    // 找 cmd_clear 函数体
    let start = s.find("pub async fn cmd_clear").expect("找不到 cmd_clear");
    let body = &s[start..(start + 3000).min(s.len())];
    assert!(
        body.contains("deleted"),
        "必须统计**实际删除成功**的数量（而不是预先用 completed.len() 当结果）"
    );
    assert!(
        body.contains("failed"),
        "必须收集失败项并在输出中体现"
    );
    assert!(
        body.contains("Err("),
        "有失败时必须返回 Err（让退出码非 0），否则脚本/Agent 无法判断"
    );
}

/// 反向：成功路径仍要给出正常的成功提示（别把功能改哑了）。
#[test]
fn success_path_still_reports_success() {
    let s = todo_src();
    let start = s.find("pub async fn cmd_clear").expect("找不到 cmd_clear");
    let body = &s[start..(start + 3000).min(s.len())];
    assert!(
        body.contains("print_success"),
        "全部成功时仍要正常提示成功"
    );
    assert!(
        body.contains("failed.is_empty()"),
        "应以「无失败」为成功路径的判据"
    );
}
