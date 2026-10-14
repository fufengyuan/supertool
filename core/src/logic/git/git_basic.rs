use super::super::git::find_git;
/// Git 基本操作 — status, log, branches, add, commit, checkout, merge
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

/// Internal helper for run_git
async fn run_git(repo_path: &str, args: &[&str]) -> Result<String, String> {
    // 验证路径存在
    if repo_path.is_empty() {
        return Err("仓库路径为空".to_string());
    }
    let path = Path::new(repo_path);
    if !path.exists() {
        return Err(format!("仓库路径不存在: {}", repo_path));
    }
    // 仓库子目录（如某个模块目录）里没有 .git 是正常的，先让 git 自己判定，
    // 只有确实不在任何工作区内才报错——否则会把「路径写法不同」误判成非仓库。
    if !path.join(".git").exists() {
        let probe = Command::new(find_git())
            .args(["rev-parse", "--is-inside-work-tree"])
            .current_dir(repo_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await;
        let inside = matches!(
            &probe,
            Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true"
        );
        if !inside {
            return Err(format!("不是 Git 仓库: {}", repo_path));
        }
    }

    let git_bin = find_git();
    let output = Command::new(&git_bin)
        .args(args)
        .current_dir(repo_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("执行 git 命令失败: {}", e))?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    if !output.status.success() {
        return Err(stderr.trim().to_string());
    }

    Ok(stdout)
}

// ============ Git 基础读取操作 ============

pub async fn git_status(repo_path: &str) -> Result<Value, String> {
    let output = run_git(repo_path, &["status", "--porcelain"]).await?;
    let files: Vec<Value> = output
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let status = line.get(0..2).unwrap_or("").trim().to_string();
            let path = line.get(3..).unwrap_or("").trim().to_string();
            let is_staged = status.starts_with("M") || status.starts_with("A") || status.starts_with("D");
            json!({
                "path": path,
                "status": status,
                "isStaged": is_staged,
                "type": if status.contains("D") { "deleted" } else if status.contains("A") { "added" } else if status.contains("M") { "modified" } else { "untracked" }
            })
        })
        .collect();
    Ok(json!({"files": files}))
}

pub async fn git_log(repo_path: &str, limit: Option<usize>) -> Result<Value, String> {
    let n = limit.unwrap_or(50);
    // %H=hash, %an=author name, %ae=author email, %aI=date ISO 8601 strict (JS parseable), %s=subject, %P=parent hashes, %d=decorate (refs)
    let fmt = "%H|%an|%ae|%aI|%s|%P|%d";
    let output = run_git(
        repo_path,
        &[
            "log",
            &format!("--format={}", fmt),
            &format!("-n{}", n),
            "--shortstat",
        ],
    )
    .await?;

    let mut commits: Vec<Value> = Vec::new();
    let lines: Vec<&str> = output.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if line.is_empty() {
            i += 1;
            continue;
        }

        let parts: Vec<&str> = line.splitn(7, '|').collect();
        if parts.len() >= 5 {
            let hash = parts[0];
            let author_name = parts[1];
            let author_email = parts[2];
            let date = parts[3];
            let message = parts[4];
            let parent_hashes = if parts.len() > 5 { parts[5] } else { "" };
            let refs_raw = if parts.len() > 6 { parts[6].trim() } else { "" };

            // Clean refs: remove "HEAD ->" prefix, parse branch/tag names
            let refs = parse_refs(refs_raw);

            // Parse shortstat from next line (e.g., " 2 files changed, 10 insertions(+), 5 deletions(-)")
            let mut file_count: Option<usize> = None;
            if i + 1 < lines.len() {
                let stat_line = lines[i + 1].trim();
                if stat_line.contains("files changed") || stat_line.contains("file changed") {
                    // Extract file count
                    if let Some(fc_str) = stat_line.split_whitespace().next() {
                        file_count = fc_str.parse().ok();
                    }
                    i += 1; // Skip stat line
                }
            }

            commits.push(json!({
                "hash": hash,
                "authorName": author_name,
                "authorEmail": author_email,
                "date": date,
                "message": message,
                "parentHashes": parent_hashes,
                "refs": refs,
                "fileCount": file_count
            }));
        }
        i += 1;
    }

    Ok(json!({"commits": commits}))
}

/// Parse refs from git log --decorate output
fn parse_refs(refs_raw: &str) -> Vec<String> {
    if refs_raw.is_empty() {
        return Vec::new();
    }
    // refs_raw format: " (HEAD -> main, origin/main, tag: v1.0)"
    let refs_str = refs_raw.trim();
    if !refs_str.starts_with('(') || !refs_str.ends_with(')') {
        return Vec::new();
    }
    let inner = &refs_str[1..refs_str.len() - 1];
    inner
        .split(',')
        .map(|r| r.trim())
        .filter(|r| !r.is_empty())
        .map(|r| {
            // Convert "tag: v1.0" to "v1.0 (tag)"
            if r.starts_with("tag: ") {
                format!("{} (tag)", r[5..].trim())
            } else {
                r.to_string()
            }
        })
        .collect()
}

pub async fn git_branches(repo_path: &str) -> Result<Value, String> {
    let output = run_git(
        repo_path,
        &[
            "branch",
            "-a",
            "--format=%(refname:short)|%(upstream:short)|%(HEAD)",
        ],
    )
    .await?;
    let mut branches: Vec<Value> = output
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let parts: Vec<&str> = line.splitn(3, '|').collect();
            let name = parts.first().unwrap_or(&"").to_string();
            let upstream = if parts.len() > 1 && !parts[1].is_empty() {
                Some(parts[1].to_string())
            } else {
                None
            };
            let is_current = parts.len() > 2 && parts[2] == "*";

            json!({
                "name": name,
                "upstream": upstream,
                "isCurrent": is_current,
                "ahead": 0,
                "behind": 0
            })
        })
        .collect();

    // Calculate ahead/behind for branches with upstream
    for branch in branches.iter_mut() {
        if let Some(upstream) = branch.get("upstream").and_then(|u| u.as_str()) {
            let branch_name = branch.get("name").and_then(|n| n.as_str()).unwrap_or("");
            // Skip remote branches (they start with "remotes/")
            if branch_name.starts_with("remotes/") {
                continue;
            }
            let count_output = run_git(
                repo_path,
                &[
                    "rev-list",
                    "--left-right",
                    "--count",
                    &format!("{}...{}", branch_name, upstream),
                ],
            )
            .await;
            if let Ok(count_str) = count_output {
                let counts: Vec<&str> = count_str.trim().split_whitespace().collect();
                if counts.len() >= 2 {
                    let ahead = counts
                        .first()
                        .and_then(|c| c.parse::<u32>().ok())
                        .unwrap_or(0);
                    let behind = counts
                        .get(1)
                        .and_then(|c| c.parse::<u32>().ok())
                        .unwrap_or(0);
                    branch["ahead"] = Value::Number(ahead.into());
                    branch["behind"] = Value::Number(behind.into());
                }
            }
        }
    }

    Ok(json!({"branches": branches}))
}

pub async fn git_current_branch(repo_path: &str) -> Result<Value, String> {
    let output = run_git(repo_path, &["branch", "--show-current"]).await?;
    Ok(json!({"branch": output.trim()}))
}

pub async fn git_diff(repo_path: &str, file: Option<&str>) -> Result<Value, String> {
    let mut args = vec!["diff", "--no-color"];
    if let Some(f) = file {
        args.push("--");
        args.push(f);
    }
    let output = run_git(repo_path, &args).await?;
    Ok(json!({"diff": output}))
}

pub async fn git_commit_diff(repo_path: &str, commit_hash: &str) -> Result<Value, String> {
    // Get commit info with --stat to show file changes summary
    let stat_output = run_git(
        repo_path,
        &[
            "show",
            "--stat",
            "--no-color",
            "--format=%H|%an|%ae|%ai|%s",
            commit_hash,
        ],
    )
    .await?;

    // Parse commit info from first line
    let lines: Vec<&str> = stat_output.lines().collect();
    let info_line = lines.first().map_or("", |v| *v);
    let info_parts: Vec<&str> = info_line.split('|').collect();

    let hash = info_parts.first().unwrap_or(&"").to_string();
    let author = info_parts.get(1).unwrap_or(&"").to_string();
    let author_email = info_parts.get(2).unwrap_or(&"").to_string();
    let date = info_parts.get(3).unwrap_or(&"").to_string();
    let message = info_parts.get(4).unwrap_or(&"").to_string();

    // Parse file changes from stat output
    let files: Vec<Value> = lines.iter()
        .skip(1)  // Skip commit info line
        .take_while(|line| !line.starts_with(" ") && !line.is_empty() && !line.contains("files changed"))
        .filter_map(|line| {
            // Format: " file_path | X insertions(+), Y deletions(-)"
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() >= 2 {
                let file_path = parts.first().unwrap_or(&"").trim();
                let changes = parts.get(1).unwrap_or(&"").trim();
                Some(json!({
                    "path": file_path,
                    "changes": changes,
                    "status": if changes.contains("insertion") || changes.contains("deletion") { "modified" } 
                              else if line.contains("new file") { "added" }
                              else if line.contains("deleted") { "deleted" }
                              else { "modified" }
                }))
            } else {
                None
            }
        })
        .collect();

    // Get full diff for each file
    let full_diff = run_git(repo_path, &["show", "--no-color", commit_hash]).await?;

    Ok(json!({
        "hash": hash,
        "author": author,
        "authorEmail": author_email,
        "date": date,
        "message": message,
        "files": files,
        "diff": full_diff
    }))
}

// ============ Git 写操作 ============

pub async fn git_commit(
    repo_path: &str,
    message: &str,
    files: Option<&[&str]>,
    signoff: bool,
    no_verify: bool,
) -> Result<Value, String> {
    if let Some(files) = files {
        if !files.is_empty() {
            let mut args = vec!["add"];
            args.extend_from_slice(files);
            run_git(repo_path, &args).await?;
        }
    }
    let mut args = vec!["commit"];
    if signoff {
        args.push("-s");
    }
    if no_verify {
        args.push("--no-verify");
    }
    args.push("-m");
    args.push(message);
    run_git(repo_path, &args).await?;
    Ok(json!({"success": true}))
}

pub async fn git_add(repo_path: &str, files: &[&str]) -> Result<Value, String> {
    if files.is_empty() {
        run_git(repo_path, &["add", "."]).await?;
    } else {
        let mut args = vec!["add"];
        args.extend_from_slice(files);
        run_git(repo_path, &args).await?;
    }
    Ok(json!({"success": true}))
}

pub async fn git_reset(repo_path: &str, file: Option<&str>) -> Result<Value, String> {
    if let Some(f) = file {
        run_git(repo_path, &["reset", "HEAD", "--", f]).await?;
    } else {
        run_git(repo_path, &["reset"]).await?;
    }
    Ok(json!({"success": true}))
}

pub async fn git_checkout(repo_path: &str, branch: &str) -> Result<Value, String> {
    run_git(repo_path, &["checkout", branch]).await?;
    Ok(json!({"success": true}))
}

pub async fn git_create_branch(
    repo_path: &str,
    branch_name: &str,
    from: Option<&str>,
) -> Result<Value, String> {
    if let Some(f) = from {
        run_git(repo_path, &["checkout", "-b", branch_name, f]).await?;
    } else {
        run_git(repo_path, &["checkout", "-b", branch_name]).await?;
    }
    Ok(json!({"success": true}))
}

pub async fn git_delete_branch(
    repo_path: &str,
    branch_name: &str,
    force: bool,
) -> Result<Value, String> {
    let flag = if force { "-D" } else { "-d" };
    run_git(repo_path, &["branch", flag, branch_name]).await?;
    Ok(json!({"success": true}))
}

pub async fn git_merge(repo_path: &str, branch: &str) -> Result<Value, String> {
    run_git(repo_path, &["merge", branch]).await?;
    Ok(json!({"success": true}))
}

pub async fn git_discard_changes(repo_path: &str, file: &str) -> Result<Value, String> {
    run_git(repo_path, &["checkout", "--", file]).await?;
    Ok(json!({"success": true}))
}

/// 列出分支，**同时支持本地仓库路径与远程 URL**。
///
/// ## 与 `git_branches` 的区别（不要混用）
///
/// - `git_branches(repo_path)` 用 `git branch -a --format=...`，
///   **只在本地仓库内有效**，且返回 `upstream`/`ahead`/`behind` 等富信息。
/// - 本函数额外支持 `http(s)://`、`git://`、`git@`、`ssh://` 形式的远程 URL，
///   走 `git ls-remote --heads`（不需要先克隆）。返回 `name` / `isCurrent` / `isRemote`。
///
/// ## 为什么要下沉到 core
///
/// 该实现原先只在 `tauri/src/commands/git.rs`（`get_git_branches`），
/// 而前端有 4 处调用它（`ProjectForm` / `useProjects` /
/// `CicdConfigWizard` / `useCicdConfig`）—— 其中 CI/CD 配置向导
/// 需要在**尚未克隆**的情况下按 URL 拉分支列表，Web 端因此完全不可用。
/// 逻辑本身零 Tauri 耦合（纯 git 子进程），故移到 core 供三端共用
/// （CLAUDE.md 第 19 条：规则/能力放到共同经过的汇聚点）。
pub async fn git_branches_for_path(repo_path: &str) -> Result<Vec<Value>, String> {
    let is_remote_url = repo_path.starts_with("http://")
        || repo_path.starts_with("https://")
        || repo_path.starts_with("git://")
        || repo_path.starts_with("git@")
        || repo_path.starts_with("ssh://");

    let git_bin = super::find_git();

    let output = if is_remote_url {
        // 远程 URL：ls-remote 拉分支，无需本地目录
        std::process::Command::new(&git_bin)
            .args(["ls-remote", "--heads", repo_path])
            .output()
            .map_err(|e| format!("Failed to run git ls-remote: {}", e))?
    } else {
        let path = std::path::Path::new(repo_path);
        if !path.exists() {
            return Err(format!("仓库路径不存在: {}", repo_path));
        }
        std::process::Command::new(&git_bin)
            .args(["branch", "-a"])
            .current_dir(repo_path)
            .output()
            .map_err(|e| format!("Failed to run git branch: {}", e))?
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git branch failed: {}", stderr.trim()));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let branches: Vec<Value> = stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let trimmed = line.trim();
            if is_remote_url {
                // ls-remote 格式：<sha>\trefs/heads/<name>
                let (_sha, ref_name) = trimmed.split_once('\t')?;
                let name = ref_name.strip_prefix("refs/heads/").unwrap_or(ref_name);
                if name.is_empty() {
                    return None;
                }
                return Some(json!({
                    "name": name, "isCurrent": false, "isRemote": true
                }));
            }
            // branch -a 格式："* main" / "  remotes/origin/dev"
            //
            // 过滤掉**符号引用**行，例如
            //     remotes/github/HEAD -> github/main
            // 它不是分支，却会出现在 `git branch -a` 里。
            // 若原样返回，CI/CD 分支下拉会列出这个假分支，
            // 用户选中后部署必然失败（git 不认这个"分支名"）。
            // 这是移植时就存在的既存行为，非本次引入。
            if trimmed.contains("->") {
                return None;
            }
            let is_current = trimmed.starts_with('*');
            let is_remote = trimmed.contains("remotes/");
            let name = if is_current {
                trimmed.trim_start_matches("* ").to_string()
            } else {
                trimmed.to_string()
            };
            Some(json!({
                "name": name, "isCurrent": is_current, "isRemote": is_remote
            }))
        })
        .collect();

    Ok(branches)
}

#[cfg(test)]
mod branches_for_path_tests {
    //! `git_branches_for_path` 的解析契约。
    //!
    //! 回归背景（2026-10-14）：该实现原先只在 Tauri 层
    //! （`commands/git.rs::get_git_branches`），前端 4 处调用它，
    //! 其中 CI/CD 配置向导要在**尚未克隆**时按远程 URL 拉分支 ——
    //! Web 端因此完全不可用。已下沉到 core 供三端共用。
    //!
    //! 本测试用**真实的临时 git 仓库**验证解析，而不是 mock 子进程：
    //! 解析逻辑（`* main` / `remotes/origin/x` / `ls-remote` 的
    //! `<sha>\trefs/heads/<name>`）正是容易写错的地方。

    use super::git_branches_for_path;

    /// 建一个带若干分支的临时仓库；返回 (TempDir 守卫, 目录, 分支名列表)。
    ///
    /// ★ 必须用 `tempfile::tempdir()`，**不要**自己拼
    ///   `temp_dir()/gitbr_{pid}_{nanos}` —— 我第一版那么写过，
    ///   结果两个测试并行时**目录名碰撞**，一个测试的
    ///   `remove_dir_all` 把另一个的仓库删了，报
    ///   `Failed to run git log: No such file or directory`，
    ///   且**单跑通过、并发才失败**（典型的"看着像实现 bug 的测试 bug"）。
    ///   返回守卫并由调用方持有，才能在测试期间保证目录不被提前清理；
    ///    dropping 时自动删除，也就不需要手写 `remove_dir_all`。
    ///   （项目里 `wireguard.rs` 的测试一直是这个写法，属既有范式。）
    fn make_repo() -> Option<(tempfile::TempDir, std::path::PathBuf, Vec<String>)> {
        let tmp = tempfile::tempdir().ok()?;
        let dir = tmp.path().to_path_buf();
        let git = super::super::find_git();
        let run = |args: &[&str]| {
            std::process::Command::new(&git)
                .args(args)
                .current_dir(&dir)
                .output()
                .ok()
        };
        run(&["init", "-q"])?;
        run(&["config", "user.email", "t@t.t"])?;
        run(&["config", "user.name", "t"])?;
        std::fs::write(dir.join("a.txt"), b"x").ok()?;
        run(&["add", "."])?;
        run(&["commit", "-qm", "init"])?;
        let branch = run(&["rev-parse", "--abbrev-ref", "HEAD"])?;
        let cur = String::from_utf8_lossy(&branch.stdout).trim().to_string();
        // 再造一个分支（分支名随默认名而变，不假设是 main）
        run(&["branch", "feature-probe"])?;
        Some((tmp, dir, vec![cur, "feature-probe".to_string()]))
    }

    #[tokio::test]
    async fn lists_local_branches_with_current_flag() {
        let Some((_tmp, dir, expected)) = make_repo() else {
            eprintln!("跳过：环境无 git");
            return;
        };
        let branches = git_branches_for_path(&dir.to_string_lossy())
            .await
            .expect("本地仓库应能列出分支");

        let names: Vec<String> = branches
            .iter()
            .map(|b| b["name"].as_str().unwrap_or("").to_string())
            .collect();
        for e in &expected {
            assert!(names.contains(e), "应含分支 {}，实际 {:?}", e, names);
        }
        // 恰好一个 isCurrent
        let current = branches
            .iter()
            .filter(|b| b["isCurrent"].as_bool().unwrap_or(false))
            .count();
        assert_eq!(current, 1, "应恰有一个当前分支，实际 {}", current);
        // 返回形状必须含前端消费的字段
        for f in ["name", "isCurrent", "isRemote"] {
            assert!(branches[0].get(f).is_some(), "返回缺少字段 {}", f);
        }
    }

    /// 符号引用行（`remotes/x/HEAD -> y`）必须被过滤。
    ///
    /// 它出现在 `git branch -a` 的输出里，但**不是分支**；
    /// 若返回给前端，CI/CD 分支下拉会出现这个假分支，
    /// 用户选中后部署必然失败。
    /// 用真实的符号引用构造（写入 `.git/refs/remotes/probe/HEAD`），
    /// 而非 mock 输出 —— 才能证明过滤的是 git 真实产出的那行。
    #[tokio::test]
    async fn symbolic_ref_lines_are_filtered() {
        let Some((_tmp, dir, _)) = make_repo() else {
            eprintln!("跳过：环境无 git");
            return;
        };
        // 先确认基线：装上符号引用后，git branch -a 必须产出 `-> ` 行
        let head_dir = dir.join(".git/refs/remotes/probe");
        std::fs::create_dir_all(&head_dir).unwrap();
        std::fs::write(head_dir.join("HEAD"), b"ref: refs/heads/main").unwrap();
        // 同一 remote 下**也要有一个真实分支**，否则下面"真实分支应保留"
        // 的断言无意义（我第一版就漏了这步，第二版又写成了 ref: 形式 ——
        // 那仍是符号引用，不是分支；远程分支引用必须存 **commit SHA**）。
        let sha = std::process::Command::new(super::super::find_git())
            .args(["rev-parse", "HEAD"])
            .current_dir(&dir)
            .output()
            .unwrap();
        let sha = String::from_utf8_lossy(&sha.stdout).trim().to_string();
        std::fs::write(head_dir.join("main"), sha).unwrap();
        let raw = std::process::Command::new(super::super::find_git())
            .args(["branch", "-a"])
            .current_dir(&dir)
            .output()
            .unwrap();
        let raw_text = String::from_utf8_lossy(&raw.stdout).to_string();
        assert!(
            raw_text.contains("->"),
            "前提失效：构造的符号引用没有出现在 git branch -a 输出里（git 行为变了？）\n{}",
            raw_text
        );

        // 关键：函数的返回里**不得**含 "->"
        let branches = git_branches_for_path(&dir.to_string_lossy()).await.unwrap();
        let names: Vec<&str> = branches
            .iter()
            .filter_map(|b| b["name"].as_str())
            .collect();
        for n in &names {
            assert!(!n.contains("->"), "符号引用行不应作为分支返回: {}", n);
        }
        // 且 probe/main 应仍存在（同一 remote 的真实分支不被误删）
        assert!(
            names.iter().any(|n| n.contains("probe/main")),
            "符号引用所在 remote 的真实分支应保留，实际 {:?}",
            names
        );
    }

    /// 不存在的本地路径必须**明确报错**，而不是返回空列表。
    /// （返回空列表会让前端以为"仓库没有分支"，掩盖真实问题。）
    #[tokio::test]
    async fn nonexistent_path_is_an_error() {
        let r = git_branches_for_path("/definitely/not/a/repo/xyz").await;
        assert!(r.is_err(), "不存在的路径应报错，而不是返回空列表");
        assert!(
            r.unwrap_err().contains("不存在"),
            "错误信息应点明路径不存在"
        );
    }
}

/// 提交列表（含 `since` 过滤），供三端共用。
///
/// ## 与 `git_log` 的区别（别混用）
///
/// - `git_log(repo_path, limit)`：返回 `Value` 数组，字段更全（含作者邮箱等）。
/// - 本函数：返回 `hash` / `subject` / `author` / `date` 四字段，
///   并支持 `since`（映射到 `git log --after=`）。前端
///   `ProjectGitPanel` / `useProjects` / `useGitManager` 用的是这一组字段。
///
/// ## 为什么下沉到 core
///
/// 原先只在 `tauri/src/commands/git.rs`（`get_git_commits`），零 Tauri 耦合。
/// 与 `git_branches_for_path` 同因：Git 面板在 Web 端因此缺失提交历史。
pub async fn git_commits_for_path(
    repo_path: &str,
    since: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<Value>, String> {
    let n = limit.unwrap_or(50);
    let fmt = "%H|||%s|||%an|||%ai";

    let mut cmd = std::process::Command::new(super::find_git());
    cmd.current_dir(repo_path);
    cmd.arg("log");
    cmd.arg(format!("--format={}", fmt));
    cmd.arg(format!("-n{}", n));
    if let Some(since_date) = since {
        // 空串表示"不过滤"；直接透传会变成 `--after=`（语义变为无效过滤）
        if !since_date.is_empty() {
            cmd.arg(format!("--after={}", since_date));
        }
    }

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to run git log: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git log failed: {}", stderr.trim()));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let commits: Vec<Value> = stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split("|||").collect();
            // 少于 4 段说明行格式异常（如 subject 里含换行被截断），丢弃而非崩
            if parts.len() >= 4 {
                Some(json!({
                    "hash": parts[0], "subject": parts[1],
                    "author": parts[2], "date": parts[3],
                }))
            } else {
                None
            }
        })
        .collect();

    Ok(commits)
}

#[cfg(test)]
mod commits_for_path_tests {
    //! `git_commits_for_path` 的解析与过滤契约（用真实临时仓库验证）。

    use super::git_commits_for_path;

    /// 同 `make_repo`：必须用 `tempfile::tempdir()`，避免并发测试目录碰撞。
    fn make_repo_with_commits() -> Option<(tempfile::TempDir, std::path::PathBuf)> {
        let tmp = tempfile::tempdir().ok()?;
        let dir = tmp.path().to_path_buf();
        let git = super::super::find_git();
        let run = |args: &[&str]| {
            std::process::Command::new(&git)
                .args(args)
                .current_dir(&dir)
                .output()
                .ok()
        };
        run(&["init", "-q"])?;
        run(&["config", "user.email", "t@t.t"])?;
        run(&["config", "user.name", "tester"])?;
        for i in 0..3 {
            std::fs::write(dir.join(format!("f{}.txt", i)), b"x").ok()?;
            run(&["add", "."])?;
            run(&["commit", "-qm", &format!("probe subject {}", i)])?;
        }
        Some((tmp, dir))
    }

    #[tokio::test]
    async fn parses_four_fields_and_honours_limit() {
        let Some((_tmp, dir)) = make_repo_with_commits() else {
            eprintln!("跳过：环境无 git");
            return;
        };
        let p = dir.to_string_lossy().to_string();

        let all = git_commits_for_path(&p, None, None).await.unwrap();
        assert_eq!(all.len(), 3, "应返回 3 条提交");
        for c in &all {
            for k in ["hash", "subject", "author", "date"] {
                assert!(c.get(k).is_some(), "缺少字段 {}", k);
            }
            // 关键：分隔符不得残留（`|||` 是内部格式，漏 split 会显在 UI 上）
            for k in ["hash", "subject", "author", "date"] {
                let v = c[k].as_str().unwrap();
                assert!(!v.contains("|||"), "字段 {} 残留分隔符: {}", k, v);
            }
        }
        assert_eq!(all[0]["author"], "tester");
        assert!(all[0]["subject"].as_str().unwrap().starts_with("probe subject"));

        let limited = git_commits_for_path(&p, None, Some(2)).await.unwrap();
        assert_eq!(limited.len(), 2, "limit 未生效");
    }

    /// `since` 传**空串**时不得变成 `--after=`（那会让过滤语义失效）。
    /// 这与 Tauri 版行为一致（它显式判了 `!since_date.is_empty()`）。
    #[tokio::test]
    async fn empty_since_does_not_filter_everything_out() {
        let Some((_tmp, dir)) = make_repo_with_commits() else {
            eprintln!("跳过：环境无 git");
            return;
        };
        let p = dir.to_string_lossy().to_string();
        let r = git_commits_for_path(&p, Some(String::new()), None).await.unwrap();
        assert_eq!(r.len(), 3, "空 since 应视为不过滤，实际 {}", r.len());
    }
}

/// 单层目录扫描（文件树懒加载用），零 Tauri 耦合。
///
/// 原先只在 `tauri/src/commands/git.rs`（`get_file_tree` +
/// 私有助手 `scan_directory_one_level`），前端 `TreeNode.vue` 用它
/// 逐层展开 Git 仓库的文件树 —— Web 因此完全看不到文件树。
///
/// 语义与桌面端一致：读的是**服务端主机的文件系统**
/// （Web 版就跑在那台主机上），不是架构边界。
///
/// 行为要点（照搬原实现，勿轻易改）：
/// - 只扫**一层**（子目录的 `children` 为 `None`，展开时再请求）；
/// - **跳过所有 `.` 开头的条目**（含 `.git`）；
/// - 排序：目录在前、同类按名称。
pub fn git_file_tree(
    repo_path: &str,
    subdir: Option<String>,
) -> Result<Vec<Value>, String> {
    let base = match subdir {
        Some(sub) => std::path::Path::new(repo_path).join(sub),
        None => std::path::PathBuf::from(repo_path),
    };
    let base_path = std::path::Path::new(repo_path);

    if !base.exists() || !base.is_dir() {
        return Err(format!("目录不存在或不是目录: {}", base.display()));
    }

    let mut entries: Vec<(String, String, bool)> = Vec::new();
    for entry in std::fs::read_dir(&base).map_err(|e| format!("无法读取目录: {}", e))? {
        let entry = entry.map_err(|e| format!("读取条目失败: {}", e))?;
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        // 跳过隐藏项（含 .git）
        if name.starts_with('.') {
            continue;
        }
        let relative = p
            .strip_prefix(base_path)
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_else(|_| p.to_string_lossy().to_string());
        entries.push((relative, name, p.is_dir()));
    }

    entries.sort_by(|a, b| match (a.2, b.2) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.1.cmp(&b.1),
    });

    Ok(entries
        .into_iter()
        .map(|(path, name, is_dir)| {
            json!({ "path": path, "name": name, "isDir": is_dir, "children": Value::Null })
        })
        .collect())
}

#[cfg(test)]
mod file_tree_tests {
    //! `git_file_tree` 的懒加载契约（用真实目录验证）。
    //!
    //! 回归背景（2026-10-14）：该实现原先只在 `tauri/src/commands/git.rs`，
    //! 前端 `TreeNode.vue` 用它逐层展开文件树 —— Web 端因此完全看不到文件树。

    use super::git_file_tree;

    fn make_tree() -> Option<(tempfile::TempDir, std::path::PathBuf)> {
        let tmp = tempfile::tempdir().ok()?;
        let root = tmp.path().to_path_buf();
        // 一个子目录 + 一个文件 + 一个隐藏项（应被跳过）
        std::fs::create_dir_all(root.join("subdir")).ok()?;
        std::fs::write(root.join("a.txt"), b"x").ok()?;
        std::fs::write(root.join(".hidden"), b"x").ok()?;
        std::fs::create_dir_all(root.join(".git")).ok()?;
        Some((tmp, root))
    }

    #[test]
    fn scans_one_level_skips_hidden_and_sorts_dirs_first() {
        let Some((_tmp, root)) = make_tree() else { return };
        let items = git_file_tree(&root.to_string_lossy(), None).unwrap();
        let names: Vec<&str> = items.iter().filter_map(|e| e["name"].as_str()).collect();

        assert!(names.contains(&"subdir"), "应含子目录，实际 {:?}", names);
        assert!(names.contains(&"a.txt"), "应含文件，实际 {:?}", names);
        // 跳过所有 `.` 开头（含 .git）
        assert!(
            !names.iter().any(|n| n.starts_with('.')),
            "隐藏项不应出现，实际 {:?}",
            names
        );
        // 目录在前
        assert_eq!(names[0], "subdir", "目录应排在最前，实际 {:?}", names);
        // 懒加载：children 一律为 null（展开时再请求）
        assert!(items.iter().all(|e| e["children"].is_null()), "children 应为 null");
        // 字段名与前端一致
        for k in ["path", "name", "isDir", "children"] {
            assert!(items[0].get(k).is_some(), "缺少字段 {}", k);
        }
    }

    /// 只扫**一层**：子目录里的内容不得出现（否则懒加载语义被破坏，
    /// 大仓库会一次性读爆）。
    #[test]
    fn does_not_recurse() {
        let Some((_tmp, root)) = make_tree() else { return };
        std::fs::write(root.join("subdir/inner.txt"), b"x").unwrap();
        let items = git_file_tree(&root.to_string_lossy(), None).unwrap();
        let names: Vec<&str> = items.iter().filter_map(|e| e["name"].as_str()).collect();
        assert!(
            !names.contains(&"inner.txt"),
            "不应递归进子目录，实际 {:?}",
            names
        );
    }

    /// `subdir` 指定时应扫该子目录，且 `path` 仍相对**仓库根**（前端按此定位）。
    #[test]
    fn subdir_is_relative_to_repo_root() {
        let Some((_tmp, root)) = make_tree() else { return };
        std::fs::write(root.join("subdir/inner.txt"), b"x").unwrap();
        let items = git_file_tree(&root.to_string_lossy(), Some("subdir".into())).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["name"], "inner.txt");
        assert_eq!(items[0]["path"], "subdir/inner.txt", "path 应相对仓库根");
    }

    #[test]
    fn missing_dir_is_an_error() {
        let r = git_file_tree("/definitely/not/here/xyz", None);
        assert!(r.is_err(), "不存在的目录应报错");
    }
}

#[cfg(test)]
mod file_at_revision_shape_tests {
    //! `git_file_at_revision` 的返回形状契约。
    //!
    //! 回归背景（2026-10-14）：Tauri 侧曾对它调 `.as_str()` 再
    //! `unwrap_or("")` —— 而本函数返回的是**对象** `{content}`，
    //! 于是**恒返回空串且不报错**。前端 `useGitManager.ts` 的注释
    //! 「原来永远不会显示」说明该 bug 被发现过，但当时是绕过而非修根因。
    //!
    //! 本测试把形状钉死：必须是对象、且含 `content` 字段。
    //! 任何一层再写 `.as_str()` 都会在类型/断言上暴露。

    // 该函数在**同级**子模块 git_advanced（经 logic::git 的 pub use 重导出）
    use crate::logic::git::git_file_at_revision;

    fn make_repo() -> Option<(tempfile::TempDir, std::path::PathBuf)> {
        let tmp = tempfile::tempdir().ok()?;
        let dir = tmp.path().to_path_buf();
        let git = super::super::find_git();
        let run = |args: &[&str]| {
            std::process::Command::new(&git).args(args).current_dir(&dir).output().ok()
        };
        run(&["init", "-q"])?;
        run(&["config", "user.email", "t@t.t"])?;
        run(&["config", "user.name", "t"])?;
        std::fs::write(dir.join("probe.txt"), b"hello-at-revision\n").ok()?;
        run(&["add", "."])?;
        run(&["commit", "-qm", "probe"])?;
        Some((tmp, dir))
    }

    #[tokio::test]
    async fn returns_object_with_content_not_bare_string() {
        let Some((_tmp, dir)) = make_repo() else {
            return;
        };
        let p = dir.to_string_lossy().to_string();
        let v = git_file_at_revision(&p, "probe.txt", "HEAD").await.unwrap();

        assert!(
            v.is_object(),
            "必须是对象 {{content}}，实际: {} —— \
             若改成裸字符串，Tauri/Web 的读取端会拿到空内容",
            v
        );
        let content = v.get("content").and_then(|c| c.as_str());
        assert!(content.is_some(), "必须含 content 字段，实际: {}", v);
        assert_eq!(content.unwrap().trim(), "hello-at-revision");
        // ★ 反向断言：对对象调 as_str 必须拿不到 —— 这正是旧 bug 的形态
        assert!(
            v.as_str().is_none(),
            "对象不应能被当作字符串读出；若这里变成了 Some，\
             说明有人把返回改成了裸字符串（或 serde 行为变了），需复查读取端"
        );
    }
}

/// 读取仓库内某个文件的文本内容。
///
/// 原先只在 `tauri/src/commands/git.rs`（`read_file_content`），
/// 前端 `useGitManager` 用它预览文件 —— **Web 端因此打不开文件**。
/// 逻辑零 Tauri 耦合（`std::fs` + 路径拼接），故下沉供三端共用。
///
/// 保留原有的两道校验（对调用方友好，且能挡住误传目录）：
/// 文件不存在 → 报错并回显路径；传的是目录 → 明确说明"不是文件"。
pub fn git_read_file(repo_path: &str, file_path: &str) -> Result<String, String> {
    let full = std::path::Path::new(repo_path).join(file_path);

    if !full.exists() {
        return Err(format!("文件不存在: {}", file_path));
    }
    if full.is_dir() {
        return Err(format!("是目录，不是文件: {}", file_path));
    }

    std::fs::read_to_string(&full).map_err(|e| format!("读取文件失败: {}", e))
}

#[cfg(test)]
mod read_file_tests {
    //! `git_read_file` 的读取与校验契约。

    use super::git_read_file;

    #[test]
    fn reads_file_and_rejects_directory_and_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.txt"), b"hello\n").unwrap();
        let r = root.to_string_lossy().to_string();

        assert_eq!(git_read_file(&r, "a.txt").unwrap(), "hello\n");

        // 目录必须明确报"不是文件"，而不是抛一个模糊的 IO 错
        let d = git_read_file(&r, "sub").unwrap_err();
        assert!(d.contains("是目录"), "目录的错误应点明，实际 {}", d);

        let m = git_read_file(&r, "nope.txt").unwrap_err();
        assert!(m.contains("文件不存在"), "缺失文件的错误应点明，实际 {}", m);
    }
}

/// 扫描若干父目录下**一层**内的 Git 仓库。
///
/// 原先只在 `tauri/src/commands/git.rs::scan_local_repos`，
/// 零 Tauri 耦合（纯 `dirs::home_dir` + `std::fs`），
/// 但 **Web 未注册** → 浏览器里 Git 仓库列表页无法自动发现仓库。
///
/// 保留原实现的三个要点，勿"顺手优化"掉：
/// 1. 不传 `directories` 时，回退到 home 下若干常见开发目录
///    （`projects`/`workspace`/`code`/`repos`/`IdeaProjects`/`WebstormProjects`），
///    一个都没有时退回 home 本身；
/// 2. 只扫**一层**（不递归，避免大目录扫爆）；
/// 3. 结果按 `path` 排序 + 去重（多个父目录可能覆盖同一路径）。
pub fn scan_local_repos(directories: Option<Vec<String>>) -> Result<Vec<Value>, String> {
    let dirs = directories.unwrap_or_else(|| {
        let home = dirs::home_dir().unwrap_or_default();
        let mut d = Vec::new();
        for sub in &[
            "projects",
            "workspace",
            "code",
            "repos",
            "IdeaProjects",
            "WebstormProjects",
        ] {
            let p = home.join(sub);
            if p.exists() && p.is_dir() {
                d.push(p.to_string_lossy().to_string());
            }
        }
        if d.is_empty() {
            d.push(home.to_string_lossy().to_string());
        }
        d
    });

    let mut repos: Vec<Value> = Vec::new();
    for scan_path_str in &dirs {
        let scan_path = std::path::Path::new(scan_path_str);
        if !scan_path.exists() || !scan_path.is_dir() {
            continue; // 不存在的父目录静默跳过（回退列表里可能含无权限项）
        }
        if let Ok(entries) = std::fs::read_dir(scan_path) {
            for entry in entries.flatten() {
                let ep = entry.path();
                if !ep.is_dir() {
                    continue;
                }
                if ep.join(".git").exists() {
                    repos.push(json!({
                        "path": ep.to_string_lossy(),
                        "name": ep.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    }));
                }
            }
        }
    }

    repos.sort_by(|a, b| a["path"].as_str().unwrap_or("").cmp(b["path"].as_str().unwrap_or("")));
    repos.dedup_by(|a, b| a["path"] == b["path"]);
    Ok(repos)
}

/// 校验一个路径是否为 Git 仓库，并返回分支 / remote。
///
/// ★ 关键约定（原注释保留）：**禁止只看 `path/.git` 是否存在** ——
/// 部署根目录或模块目录可能是仓库的**子目录**，天然没有 `.git`。
/// 必须用 `git rev-parse --is-inside-work-tree` 让 git 自己判定。
pub fn validate_repo_path(path: String) -> Result<Value, String> {
    let invalid = |err: &str| {
        Ok(json!({ "valid": false, "branch": "", "remote": "", "error": err }))
    };

    let pb = std::path::Path::new(&path);
    if !pb.exists() {
        return invalid("Path does not exist");
    }
    if !pb.is_dir() {
        return invalid("Path is not a directory");
    }

    let git = super::find_git();
    let probe = std::process::Command::new(&git)
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(&path)
        .output();
    let inside = matches!(
        &probe,
        Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true"
    );
    if !inside {
        return invalid("Not a git repository (git rev-parse failed)");
    }

    let branch_out = std::process::Command::new(&git)
        .args(["-C", &path, "branch", "--show-current"])
        .output()
        .map_err(|e| format!("Failed to get branch: {}", e))?;
    let branch = if branch_out.status.success() {
        String::from_utf8_lossy(&branch_out.stdout).trim().to_string()
    } else {
        "(detached HEAD)".to_string()
    };

    // remote 缺失时**不报错**（本地仓库常无 origin），返回空串
    let remote_out = std::process::Command::new(&git)
        .args(["-C", &path, "remote", "get-url", "origin"])
        .output();
    let remote = match &remote_out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => String::new(),
    };

    Ok(json!({ "valid": true, "branch": branch, "remote": remote, "error": Value::Null }))
}

#[cfg(test)]
mod repo_scan_tests {
    //! `scan_local_repos` / `validate_repo_path` 的契约。
    //!
    //! 回归背景（2026-10-14）：两者原先只在 Tauri 层，Web 未注册 ——
    //! Git 仓库列表页既不能自动发现仓库、也不能校验添加的路径。

    use super::{scan_local_repos, validate_repo_path};

    fn git_init(dir: &std::path::Path) -> bool {
        let git = super::super::find_git();
        std::process::Command::new(&git)
            .args(["init", "-q"])
            .current_dir(dir)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    #[test]
    fn finds_only_one_level_repos_and_dedups() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path();
        // 两个仓库（一层）+ 一个非仓库目录 + 一个嵌套仓库（二层，不应被发现）
        for n in ["repoA", "repoB"] {
            let d = parent.join(n);
            std::fs::create_dir_all(&d).unwrap();
            git_init(&d);
        }
        let plain = parent.join("notarepo");
        std::fs::create_dir_all(&plain).unwrap();
        let nested = parent.join("repoA/inner");
        std::fs::create_dir_all(&nested).unwrap();
        git_init(&nested);

        let dirs = vec![parent.to_string_lossy().to_string()];
        let found = scan_local_repos(Some(dirs.clone())).unwrap();
        let names: Vec<&str> = found.iter().filter_map(|r| r["name"].as_str()).collect();
        assert!(names.contains(&"repoA") && names.contains(&"repoB"), "应发现两个仓库: {:?}", names);
        assert!(!names.contains(&"notarepo"), "非仓库目录不该出现");
        assert!(!names.contains(&"inner"), "只扫一层，嵌套仓库不该出现: {:?}", names);

        // 传重复父目录 → 结果应按 path 去重
        let dup = vec![dirs[0].clone(), dirs[0].clone()];
        let again = scan_local_repos(Some(dup)).unwrap();
        let paths: Vec<&str> = again.iter().filter_map(|r| r["path"].as_str()).collect();
        let mut uniq = paths.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(paths.len(), uniq.len(), "结果应已去重: {:?}", paths);
    }

    /// `Some(vec![])` 按原语义是"什么都没扫"（返回空），
    /// 只有 `None` 才走默认目录 —— Web 接线处负责把空数组映射为 `None`。
    /// 本测试锁住 core 的这个语义，防止有人"顺手"改成空即默认，
    /// 那会改变桌面端既有行为。
    #[test]
    fn empty_directories_means_scan_nothing() {
        let found = scan_local_repos(Some(vec![])).unwrap();
        assert!(found.is_empty(), "空列表应扫不到任何仓库，实际 {}", found.len());
    }

    #[test]
    fn validates_only_real_repos() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("r");
        std::fs::create_dir_all(&repo).unwrap();
        git_init(&repo);

        let v = validate_repo_path(repo.to_string_lossy().to_string()).unwrap();
        assert_eq!(v["valid"], true, "真实仓库应 valid: {:?}", v);
        assert!(v["branch"].is_string(), "应返回分支字段");

        let plain = tmp.path().join("p");
        std::fs::create_dir_all(&plain).unwrap();
        let v2 = validate_repo_path(plain.to_string_lossy().to_string()).unwrap();
        assert_eq!(v2["valid"], false, "非仓库目录应 invalid");

        let v3 = validate_repo_path("/definitely/not/here".into()).unwrap();
        assert_eq!(v3["valid"], false);
        assert!(v3["error"].as_str().unwrap().contains("does not exist"));
    }

    /// ★ 关键约定：**仓库的子目录**也算仓库。
    /// 原注释明确禁止"只看 path/.git"——部署根/模块目录常是仓库子目录，
    /// 天然没有 `.git`。若改成 existence 检查，这条会失败。
    #[test]
    fn subdirectory_of_repo_is_also_valid() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("r");
        let sub = repo.join("src/deep");
        std::fs::create_dir_all(&sub).unwrap();
        git_init(&repo);
        assert!(!sub.join(".git").exists(), "前提：子目录本身没有 .git");

        let v = validate_repo_path(sub.to_string_lossy().to_string()).unwrap();
        assert_eq!(
            v["valid"], true,
            "仓库的子目录也是有效仓库（原约定：用 git rev-parse，而非看 .git 存在）: {:?}",
            v
        );
    }
}
