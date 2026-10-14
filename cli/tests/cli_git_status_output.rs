//! `stool git status` 必须给出**正确答案**（而不是恒定"有未提交更改"）。
//!
//! ## 背景（2026-10-15）
//!
//! CLI 读的是 `currentBranch` / `isClean` / `ahead` / `behind`，
//! 而 core 的 `git_status` 只返回 `{files: [...]}`
//! （前端 `useGitManager` 读的就是 `res.files`）。
//! 四个键全部走 `unwrap_or` 兜底 →
//!
//!     $ stool git status --path <干净仓库>
//!       Git 状态: /path (?):
//!         干净: ❌ 有未提交更改      ← 仓库其实是干净的
//!
//! **稳定地给出错误答案**，比崩溃更危险：任何靠它判断的脚本/Agent
//! 都会被误导（比如在"还有未提交改动"时拒绝发布，或反过来以为没改动）。
//!
//! 现在改为：由 `files.is_empty()` 推导干净与否；
//! 分支与 ahead/behind 用 core 的 `git_branches`（`{branches:[{name,isCurrent,ahead,behind}]}`）。
//!
//! ## 为什么测源码而不是跑二进制
//!
//! 集成测试里跑 `stool` 需要构建产物与真实 git，成本高于收益；
//! 这里的失效模式就是"读不存在的键 + unwrap_or 静默兜底"，
//! 断言源码不再出现该模式即可锁住回归。
//! 行为正确性已在本轮用干净/脏两种仓库手工实测确认。

use std::process::Command;

fn src() -> String {
    String::from_utf8_lossy(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/git.rs"),
        )
        .expect("读不到 cli/src/commands/git.rs"),
    )
    .to_string()
}

#[test]
fn git_status_does_not_read_nonexistent_keys() {
    let s = src();
    for bad in ["\"currentBranch\"", "\"isClean\""] {
        assert!(
            !s.contains(bad),
            "git.rs 不得读 `{bad}` —— core 的 git_status 不产出该键，\
             读它会让干净仓库恒显示「有未提交更改」。"
        );
    }
}

#[test]
fn git_status_derives_clean_from_files() {
    let s = src();
    assert!(
        s.contains("files.is_empty()"),
        "干净与否必须由 `files.is_empty()` 推导（唯一可靠的判据）。"
    );
    assert!(
        s.contains("get(\"files\")"),
        "必须从 core 真实返回的 `files` 取数据。"
    );
}

#[test]
fn git_status_handles_the_branches_wrapper_shape() {
    let s = src();
    // core `git_branches` 返回 {branches: [...]}；只按裸数组取会恒走到 "?" 兜底。
    assert!(
        s.contains("get(\"branches\")"),
        "取分支时必须处理 core 的 `{{branches: [...]}}` 外层包装 \
         （我第一版按裸数组取，分支恒显示 ?）。"
    );
}

/// 行为验证：真的跑一次 git，确认"干净"判定与 git 一致。
#[test]
fn clean_detection_matches_git_on_a_real_repo() {
    let dir = std::env::temp_dir().join(format!("cligit_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} 失败: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-q"]);
    run(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "i"]);

    let porcelain_is_empty = Command::new("git")
        .arg("-C")
        .arg(&dir)
        .arg("status")
        .arg("--porcelain")
        .output()
        .unwrap()
        .stdout
        .is_empty();
    assert!(porcelain_is_empty, "测试前提：仓库应当是干净的");

    // 与 CLI 判据等价：files 为空 ⇔ 干净
    let core_files_empty = || {
        // core 的 `run_git` 走 tokio 子进程 → 必须 enable_all，
        // 否则报 "IO is disabled"（我第一版只 build() 就踩到了）。
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let v = supertool_core::logic::git::git_status(dir.to_str().unwrap())
                .await
                .expect("git_status 应成功");
            v.get("files")
                .and_then(|f| f.as_array())
                .map(|a| a.is_empty())
                .unwrap_or(false)
        })
    };
    assert!(
        core_files_empty(),
        "干净仓库上 `files` 必须为空 —— CLI 由它推导「干净: ✅」"
    );

    std::fs::write(dir.join("dirty.txt"), b"x").unwrap();
    assert!(
        !core_files_empty(),
        "有未跟踪文件时 `files` 必须非空 —— 否则 CLI 会漏报改动"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
