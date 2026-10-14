use crate::output::*;
use crate::runtime::CliRuntime;
use crate::types::*;
use anyhow::Result;

pub async fn cmd_git(runtime: &mut CliRuntime, action: &GitCommands) -> Result<()> {
    match action {
        GitCommands::List { json } => {
            let repos: Vec<serde_json::Value> = runtime
                .core
                .db_read(|conn| {
                    // 注意：这里是「手写列清单」，不是 SELECT * 的直通。
                    // 因此每加一列都要在此同步 —— 曾经漏掉 name，
                    // 导致 CLI 输出的仓库列表里没有仓库名（只有 path），
                    // 而库里 name 一直有值（2026-10-13 实测发现）。
                    // 加列时对照 core/src/db/git_repo.rs 的 GitRepo 结构体。
                    let mut stmt = conn
                        .prepare("SELECT * FROM git_repos ORDER BY createdAt DESC")
                        .expect("prepare git_repos");
                    let rows: Vec<serde_json::Value> = stmt
                        .query_map([], |row| {
                            Ok(serde_json::json!({
                                "id": row.get::<_, String>("id")?,
                                "name": row.get::<_, String>("name")?,
                                "path": row.get::<_, String>("path")?,
                                "remote": row.get::<_, Option<String>>("remote")?,
                                "branch": row.get::<_, Option<String>>("branch")?,
                                "lastOpened": row.get::<_, Option<String>>("lastOpened")?,
                                "createdAt": row.get::<_, String>("createdAt")?,
                                "updatedAt": row.get::<_, String>("updatedAt")?,
                            }))
                        })
                        .expect("query git_repos")
                        .filter_map(|r| r.ok())
                        .collect();
                    rows
                })
                .map_err(|e| anyhow::anyhow!("查询仓库列表失败: {}", e))?;

            if *json || runtime.json_mode {
                print_json(&repos);
            } else {
                println!("\n  Git 仓库 ({}):", repos.len());
                for r in &repos {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let name = r.get("path").and_then(|v| v.as_str()).unwrap_or("");
                    println!("  {}  {}", id, name);
                }
            }
        }
        GitCommands::Status { path, json } => {
            let resp = runtime
                .core
                .git_status(path)
                .await
                .map_err(|e| anyhow::anyhow!("状态查询失败: {}", e))?;
            if *json || runtime.json_mode {
                print_json(&resp);
            } else {
                // ★ 只能读 `git_status` **真的返回**的东西。
                //
                // core 的 `git_status` 是 `{files: [{path,status,isStaged,type}]}`
                // （前端 `useGitManager` 读的就是 `res.files`）。
                // 这里原先读的是 `currentBranch` / `isClean` / `ahead` / `behind`
                // —— **四个键 core 从不产出**，于是每个都走 `unwrap_or` 兜底，
                // 结果是 CLI **给出一个错误答案**（比报错更糟）：
                //
                //     $ stool git status --path <一个干净的仓库>
                //       Git 状态: /path (?):
                //         干净: ❌ 有未提交更改     ← 实际是干净的！
                //
                // 因为 `isClean` 缺失 → `unwrap_or(false)` → 永远显示"有未提交更改"。
                // 分支同理恒为 `(?)`。
                //
                // 正确做法：**由 files 推导**干净与否；
                // 分支/领先落后用 core 真正提供的 `git_branches` 取。
                // ★ 只能读 core **真的返回**的东西。
                //
                // core 的 `git_status` → `{files: [{path,status,isStaged,type}]}`
                // （前端 `useGitManager` 读的就是 `res.files`）。
                // 这里原先读的是 `currentBranch` / `isClean` / `ahead` / `behind`
                // —— 四个键 core 从不产出，每个都走 `unwrap_or` 兜底，
                // 于是 CLI **给出一个错误答案**（比报错更糟）：
                //
                //     $ stool git status --path <一个干净的仓库>
                //       Git 状态: /path (?):
                //         干净: ❌ 有未提交更改      ← 仓库其实是干净的！
                //
                // 因为 `isClean` 缺失 → `unwrap_or(false)` → 恒显示"有未提交更改"，
                // 分支恒为 `(?)`。任何靠 `stool git status` 判断的脚本/Agent
                // 都会被稳定地误导。
                //
                // 正确做法：干净与否**由 files 推导**；
                // 分支与领先/落后用 core 的 `git_branches`
                // （返回 `{name, upstream, isCurrent, ahead, behind}`，
                // ahead/behind 由 core 实际计算）。
                let files = resp
                    .get("files")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let clean = files.is_empty();
                let (branch, ahead, behind) = runtime
                    .core
                    .git_branches(path)
                    .await
                    .ok()
                    .and_then(|b| {
                        // core 的 `git_branches` 返回 `{branches: [...]}`
                        // （我第一版按裸数组取，结果恒走到 "?" 兜底）。
                        // 两种形状都兼容，避免 core 将来改回去又踩一次。
                        let list = b
                            .get("branches")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .or_else(|| b.as_array().cloned())
                            .unwrap_or_default();
                        let cur = list.iter().find(|x| {
                            x.get("isCurrent").and_then(|v| v.as_bool()).unwrap_or(false)
                        })?;
                        Some((
                            cur.get("name").and_then(|v| v.as_str()).unwrap_or("?").to_string(),
                            cur.get("ahead").and_then(|v| v.as_u64()).unwrap_or(0),
                            cur.get("behind").and_then(|v| v.as_u64()).unwrap_or(0),
                        ))
                    })
                    .unwrap_or_else(|| ("?".to_string(), 0, 0));
                println!("\n  Git 状态: {} ({}):", path, branch);
                println!("  {}", "─".repeat(40));
                println!(
                    "    干净: {}",
                    if clean {
                        "✅"
                    } else {
                        "❌ 有未提交更改"
                    }
                );
                if ahead > 0 || behind > 0 {
                    println!("    领先: {} | 落后: {}", ahead, behind);
                }
                if let Some(files) = resp.get("files").and_then(|v| v.as_array()) {
                    if !files.is_empty() {
                        println!("    变更文件:");
                        for f in files {
                            println!(
                                "      {} {}",
                                f.get("path").and_then(|v| v.as_str()).unwrap_or(""),
                                f.get("status").and_then(|v| v.as_str()).unwrap_or("")
                            );
                        }
                    }
                }
            }
        }
        GitCommands::Log { path, limit, json } => {
            let resp = runtime
                .core
                .git_log(path, Some(*limit))
                .await
                .map_err(|e| anyhow::anyhow!("日志查询失败: {}", e))?;
            if *json || runtime.json_mode {
                print_json(&resp);
            } else {
                let logs: Vec<serde_json::Value> = resp.as_array().cloned().unwrap_or_default();
                println!("\n  Git 提交历史 ({}):", path);
                println!("  {}", "─".repeat(60));
                for l in &logs {
                    let hash = l
                        .get("hash")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .get(..7)
                        .unwrap_or("");
                    let msg = l.get("message").and_then(|v| v.as_str()).unwrap_or("");
                    let author = l.get("author").and_then(|v| v.as_str()).unwrap_or("");
                    let date = l
                        .get("date")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .get(..16)
                        .unwrap_or("");
                    println!("    {} {} | {} | {}", hash, msg, author, date);
                }
            }
        }
        GitCommands::Branches { path, json } => {
            let resp = runtime
                .core
                .git_branches(path)
                .await
                .map_err(|e| anyhow::anyhow!("分支查询失败: {}", e))?;
            if *json || runtime.json_mode {
                print_json(&resp);
            } else {
                let branches: Vec<serde_json::Value> = resp.as_array().cloned().unwrap_or_default();
                println!("\n  Git 分支 ({}):", path);
                for b in &branches {
                    let name = b.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let current = b.get("current").and_then(|v| v.as_bool()).unwrap_or(false);
                    let marker = if current { "* " } else { "  " };
                    println!("    {}{}", marker, name);
                }
            }
        }
        GitCommands::Pull { path, json } => {
            runtime.set_json(*json);
            let resp = runtime
                .core
                .git_pull(path)
                .await
                .map_err(|e| anyhow::anyhow!("Pull 失败: {}", e))?;
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                if runtime.json_mode {
                    print_json(&resp);
                } else {
                    print_success(&format!("Pull 成功: {}", path));
                }
            } else {
                anyhow::bail!(
                    "Pull 失败: {}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                );
            }
        }
        GitCommands::Push { path, json } => {
            runtime.set_json(*json);
            let resp = runtime
                .core
                .git_push(path)
                .await
                .map_err(|e| anyhow::anyhow!("Push 失败: {}", e))?;
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                if runtime.json_mode {
                    print_json(&resp);
                } else {
                    print_success(&format!("Push 成功: {}", path));
                }
            } else {
                anyhow::bail!(
                    "Push 失败: {}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                );
            }
        }
        GitCommands::Commit {
            path,
            message,
            files,
            json,
        } => {
            runtime.set_json(*json);
            let file_refs: Vec<String> = files.as_ref().cloned().unwrap_or_default();
            let resp = if file_refs.is_empty() {
                runtime.core.git_commit(path, message, None).await
            } else {
                let refs: Vec<&str> = file_refs.iter().map(|s| s.as_str()).collect();
                runtime.core.git_commit(path, message, Some(&refs)).await
            }
            .map_err(|e| anyhow::anyhow!("{}", e))?;
            let resp_val: serde_json::Value = resp;
            if resp_val
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                if runtime.json_mode {
                    print_json(&resp_val);
                } else {
                    let hash = resp_val.get("hash").and_then(|v| v.as_str()).unwrap_or("");
                    print_success(&format!("提交成功: {} ({})", message, hash));
                }
            } else {
                anyhow::bail!(
                    "提交失败: {}",
                    resp_val
                        .get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                );
            }
        }
        GitCommands::Checkout { path, branch, json } => {
            runtime.set_json(*json);
            let resp = runtime
                .core
                .git_checkout(path, branch)
                .await
                .map_err(|e| anyhow::anyhow!("切换失败: {}", e))?;
            if resp
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                if runtime.json_mode {
                    print_json(&resp);
                } else {
                    print_success(&format!("已切换到分支: {}", branch));
                }
            } else {
                anyhow::bail!(
                    "切换失败: {}",
                    resp.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("未知错误")
                );
            }
        }
    }
    Ok(())
}
