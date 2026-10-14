//! 自动生成的逐字移植命令分发
//!
//! 由 scripts/gen_verbatim.py 生成，两类来源：
//! 1. tauri/src/commands/ 纯直通命令——函数体逐字复制、仅 `core.`→`state.core.`、按类型绑参。
//! 2. core/src/commands_*.rs 已下沉命令——直接调 `supertool_core::commands_xxx::fn()`。
//! 语义与桌面端一致。请勿手动编辑本文件，重跑生成即可覆盖。

use serde_json::Value;

use crate::{auth::CurrentUser, state::AppState};

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
        .ok_or_else(|| format!("missing param: {}", key))
}
fn arg_str_opt(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}
fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}
fn arg_i64(args: &Value, key: &str) -> i64 {
    args.get(key).and_then(|v| v.as_i64()).unwrap_or(0)
}
fn arg_value(args: &Value, key: &str) -> Value {
    args.get(key).cloned().unwrap_or(Value::Null)
}
fn from_args_or_default<T: serde::de::DeserializeOwned + Default>(args: &Value, key: &str) -> T {
    args.get(key).cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}
fn from_args_or_none<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Option<T> {
    args.get(key).cloned().and_then(|v| serde_json::from_value(v).ok())
}

/// 逐字移植命令分发；未命中返回 None（回落到 generated / 手写表）
pub async fn dispatch_verbatim(
    state: &AppState,
    _user: &CurrentUser,
    cmd: &str,
    args: Value,
) -> Option<Result<Value, String>> {
    const NOT_FOUND: &str = "__gen_verbatim_not_found__";
    let result: Result<Value, String> = async {
        match cmd {
        // ===== git :: get_git_commit_detail =====
        "get_git_commit_detail" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let commit_hash = arg_str(&args, "commitHash")?;

    supertool_core::logic::git::git_commit_diff(&repo_path, &commit_hash)
            .await
            .map_err(|e| format!("获取提交详情失败: {}", e))

        },
        // ===== git :: git_status =====
        "git_status" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_status(&repo_path)
            .await
            .map_err(|e| format!("获取状态失败: {}", e))

        },
        // ===== git :: git_current_branch =====
        "git_current_branch" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_current_branch(&repo_path)
            .await
            .map_err(|e| format!("获取当前分支失败: {}", e))

        },
        // ===== git :: git_branches =====
        "git_branches" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_branches(&repo_path)
            .await
            .map_err(|e| format!("获取分支列表失败: {}", e))

        },
        // ===== git :: git_log =====
        "git_log" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let limit = args.get("limit").and_then(|v| v.as_u64()).map(|v| v as usize);

    supertool_core::logic::git::git_log(&repo_path, limit)
            .await
            .map_err(|e| format!("获取日志失败: {}", e))

        },
        // ===== git :: git_diff =====
        "git_diff" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let file = arg_str_opt(&args, "file");

    supertool_core::logic::git::git_diff(&repo_path, file.as_deref())
            .await
            .map_err(|e| format!("获取差异失败: {}", e))

        },
        // ===== git :: git_add =====
        "git_add" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let files: Vec<String> = from_args_or_default(&args, "files");

    let files_ref: Vec<&str> = files.iter().map(|s| s.as_str()).collect();
        supertool_core::logic::git::git_add(&repo_path, &files_ref)
            .await
            .map_err(|e| format!("添加文件失败: {}", e))

        },
        // ===== git :: git_reset =====
        "git_reset" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let file = arg_str_opt(&args, "file");

    supertool_core::logic::git::git_reset(&repo_path, file.as_deref())
            .await
            .map_err(|e| format!("重置文件失败: {}", e))

        },
        // ===== git :: git_commit =====
        "git_commit" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let message = arg_str(&args, "message")?;
            let files: Option<Vec<String>> = from_args_or_none(&args, "files");
            let signoff = args.get("signoff").and_then(|v| v.as_bool());
            let no_verify = args.get("noVerify").and_then(|v| v.as_bool());

    let signoff = signoff.unwrap_or(false);
        let no_verify = no_verify.unwrap_or(false);
        // Handle files: convert to Vec<&str> if provided
        match files {
            Some(f) if !f.is_empty() => {
                let files_str: Vec<&str> = f.iter().map(|s| s.as_str()).collect();
                supertool_core::logic::git::git_commit(&repo_path, &message, Some(&files_str), signoff, no_verify)
                    .await
                    .map_err(|e| format!("提交失败: {}", e))
            }
            _ => supertool_core::logic::git::git_commit(&repo_path, &message, None, signoff, no_verify)
                .await
                .map_err(|e| format!("提交失败: {}", e)),
        }

        },
        // ===== git :: git_checkout =====
        "git_checkout" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let branch = arg_str(&args, "branch")?;

    supertool_core::logic::git::git_checkout(&repo_path, &branch)
            .await
            .map_err(|e| format!("切换分支失败: {}", e))

        },
        // ===== git :: git_create_branch =====
        "git_create_branch" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let branch_name = arg_str(&args, "branchName")?;
            let from = arg_str_opt(&args, "from");

    supertool_core::logic::git::git_create_branch(&repo_path, &branch_name, from.as_deref())
            .await
            .map_err(|e| format!("创建分支失败: {}", e))

        },
        // ===== git :: git_delete_branch =====
        "git_delete_branch" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let branch_name = arg_str(&args, "branchName")?;
            let force = arg_bool(&args, "force");

    supertool_core::logic::git::git_delete_branch(&repo_path, &branch_name, force)
            .await
            .map_err(|e| format!("删除分支失败: {}", e))

        },
        // ===== git :: git_merge =====
        "git_merge" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let branch = arg_str(&args, "branch")?;

    supertool_core::logic::git::git_merge(&repo_path, &branch)
            .await
            .map_err(|e| format!("合并失败: {}", e))

        },
        // ===== git :: git_pull =====
        "git_pull" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_pull(&repo_path)
            .await
            .map_err(|e| format!("拉取失败: {}", e))

        },
        // ===== git :: git_push =====
        "git_push" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_push(&repo_path)
            .await
            .map_err(|e| format!("推送失败: {}", e))

        },
        // ===== git :: git_force_push =====
        "git_force_push" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_force_push(&repo_path)
            .await
            .map_err(|e| format!("强制推送失败: {}", e))

        },
        // ===== git :: git_fetch =====
        "git_fetch" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let remote = arg_str_opt(&args, "remote");

    supertool_core::logic::git::git_fetch(&repo_path, remote.as_deref())
            .await
            .map_err(|e| format!("获取远程信息失败: {}", e))

        },
        // ===== git :: git_remotes =====
        "git_remotes" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_remotes(&repo_path)
            .await
            .map_err(|e| format!("获取远程列表失败: {}", e))

        },
        // ===== git :: git_discard_changes =====
        "git_discard_changes" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let file = arg_str(&args, "file")?;

    supertool_core::logic::git::git_discard_changes(&repo_path, &file)
            .await
            .map_err(|e| format!("丢弃更改失败: {}", e))

        },
        // ===== git :: git_stash_save =====
        "git_stash_save" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let message = arg_str_opt(&args, "message");
            let include_untracked = arg_bool(&args, "includeUntracked");
            let keep_index = arg_bool(&args, "keepIndex");

    supertool_core::logic::git::git_stash_save(
            &repo_path,
            message.as_deref(),
            include_untracked,
            keep_index,
        )
        .await
        .map_err(|e| format!("保存stash失败: {}", e))

        },
        // ===== git :: git_stash_list =====
        "git_stash_list" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_stash_list(&repo_path)
            .await
            .map_err(|e| format!("获取stash列表失败: {}", e))

        },
        // ===== git :: git_stash_show =====
        "git_stash_show" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let stash_ref = arg_str_opt(&args, "stashRef");

    supertool_core::logic::git::git_stash_show(&repo_path, stash_ref.as_deref())
            .await
            .map_err(|e| format!("获取stash内容失败: {}", e))

        },
        // ===== git :: git_stash_apply =====
        "git_stash_apply" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let stash_ref = arg_str_opt(&args, "stashRef");

    supertool_core::logic::git::git_stash_apply(&repo_path, stash_ref.as_deref())
            .await
            .map_err(|e| format!("应用stash失败: {}", e))

        },
        // ===== git :: git_stash_pop =====
        "git_stash_pop" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let stash_ref = arg_str_opt(&args, "stashRef");

    supertool_core::logic::git::git_stash_pop(&repo_path, stash_ref.as_deref())
            .await
            .map_err(|e| format!("弹出stash失败: {}", e))

        },
        // ===== git :: git_stash_drop =====
        "git_stash_drop" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let stash_ref = arg_str_opt(&args, "stashRef");

    supertool_core::logic::git::git_stash_drop(&repo_path, stash_ref.as_deref())
            .await
            .map_err(|e| format!("删除stash失败: {}", e))

        },
        // ===== git :: git_list_tags =====
        "git_list_tags" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_list_tags(&repo_path)
            .await
            .map_err(|e| format!("获取tag列表失败: {}", e))

        },
        // ===== git :: git_create_tag =====
        "git_create_tag" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let tag_name = arg_str(&args, "tagName")?;
            let message = arg_str_opt(&args, "message");
            let force = arg_bool(&args, "force");

    supertool_core::logic::git::git_create_tag(&repo_path, &tag_name, message.as_deref(), force)
            .await
            .map_err(|e| format!("创建tag失败: {}", e))

        },
        // ===== git :: git_delete_tag =====
        "git_delete_tag" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let tag_name = arg_str(&args, "tagName")?;

    supertool_core::logic::git::git_delete_tag(&repo_path, &tag_name)
            .await
            .map_err(|e| format!("删除tag失败: {}", e))

        },
        // ===== git :: git_rebase =====
        "git_rebase" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let target_branch = arg_str(&args, "targetBranch")?;
            let onto = arg_str_opt(&args, "onto");

    supertool_core::logic::git::git_rebase(&repo_path, &target_branch, onto.as_deref())
            .await
            .map_err(|e| format!("rebase失败: {}", e))

        },
        // ===== git :: git_rebase_abort =====
        "git_rebase_abort" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_rebase_abort(&repo_path)
            .await
            .map_err(|e| format!("中止rebase失败: {}", e))

        },
        // ===== git :: git_rebase_continue =====
        "git_rebase_continue" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_rebase_continue(&repo_path)
            .await
            .map_err(|e| format!("继续rebase失败: {}", e))

        },
        // ===== git :: git_rebase_interactive =====
        "git_rebase_interactive" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let base_commit = arg_str(&args, "baseCommit")?;
            let operations: Vec<Value> = from_args_or_default(&args, "operations");

    supertool_core::logic::git::git_rebase_interactive(&repo_path, &base_commit, operations)
            .await
            .map_err(|e| format!("交互式rebase失败: {}", e))

        },
        // ===== git :: git_rebase_todo_list =====
        "git_rebase_todo_list" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let base_commit = arg_str(&args, "baseCommit")?;

    supertool_core::logic::git::git_rebase_todo_list(&repo_path, &base_commit)
            .await
            .map_err(|e| format!("获取rebase todo列表失败: {}", e))

        },
        // ===== git :: git_file_history =====
        "git_file_history" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let file_path = arg_str(&args, "filePath")?;
            let limit = args.get("limit").and_then(|v| v.as_u64()).map(|v| v as usize);

    supertool_core::logic::git::git_file_history(&repo_path, &file_path, limit)
            .await
            .map_err(|e| format!("获取文件历史失败: {}", e))

        },
        // ===== git :: git_unpushed_commits =====
        "git_unpushed_commits" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_unpushed_commits(&repo_path)
            .await
            .map_err(|e| format!("获取未推送提交失败: {}", e))

        },
        // ===== git :: git_cherry_pick =====
        "git_cherry_pick" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let commit_hash = arg_str(&args, "commitHash")?;
            let no_commit = arg_bool(&args, "noCommit");

    supertool_core::logic::git::git_cherry_pick(&repo_path, &commit_hash, no_commit)
            .await
            .map_err(|e| format!("cherry-pick失败: {}", e))

        },
        // ===== git :: git_revert =====
        "git_revert" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let commit_hash = arg_str(&args, "commitHash")?;
            let no_commit = arg_bool(&args, "noCommit");

    supertool_core::logic::git::git_revert(&repo_path, &commit_hash, no_commit)
            .await
            .map_err(|e| format!("revert失败: {}", e))

        },
        // ===== git :: git_amend_commit =====
        "git_amend_commit" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let message = arg_str(&args, "message")?;

    supertool_core::logic::git::git_amend_commit(&repo_path, &message)
            .await
            .map_err(|e| format!("修改提交失败: {}", e))

        },
        // ===== git :: git_reset_to_commit =====
        "git_reset_to_commit" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let commit_hash = arg_str(&args, "commitHash")?;
            let mode = arg_str(&args, "mode")?;

    supertool_core::logic::git::git_reset_to_commit(&repo_path, &commit_hash, &mode)
            .await
            .map_err(|e| format!("重置到提交失败: {}", e))

        },
        // ===== git :: git_file_blame =====
        "git_file_blame" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let file_path = arg_str(&args, "filePath")?;

    supertool_core::logic::git::git_file_blame(&repo_path, &file_path)
            .await
            .map_err(|e| format!("获取blame失败: {}", e))

        },
        // ===== git :: git_submodule_list =====
        "git_submodule_list" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_submodule_list(&repo_path)
            .await
            .map_err(|e| format!("获取子模块列表失败: {}", e))

        },
        // ===== git :: git_submodule_init =====
        "git_submodule_init" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let recursive = arg_bool(&args, "recursive");

    supertool_core::logic::git::git_submodule_init(&repo_path, recursive)
            .await
            .map_err(|e| format!("初始化子模块失败: {}", e))

        },
        // ===== git :: git_add_remote =====
        "git_add_remote" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let name = arg_str(&args, "name")?;
            let url = arg_str(&args, "url")?;

    supertool_core::logic::git::git_add_remote(&repo_path, &name, &url)
            .await
            .map_err(|e| format!("添加远程仓库失败: {}", e))

        },
        // ===== git :: git_delete_remote =====
        "git_delete_remote" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let name = arg_str(&args, "name")?;

    supertool_core::logic::git::git_remove_remote(&repo_path, &name)
            .await
            .map_err(|e| format!("删除远程仓库失败: {}", e))

        },
        // ===== git :: git_rename_branch =====
        "git_rename_branch" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let old_name = arg_str(&args, "oldName")?;
            let new_name = arg_str(&args, "newName")?;

    supertool_core::logic::git::git_rename_branch(&repo_path, &old_name, &new_name)
            .await
            .map_err(|e| format!("重命名分支失败: {}", e))

        },
        // ===== git :: git_diff_branches =====
        "git_diff_branches" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let target = arg_str(&args, "target")?;

    supertool_core::logic::git::git_compare_branches(&repo_path, &target, None)
            .await
            .map_err(|e| format!("对比分支失败: {}", e))

        },
        // ===== git :: git_push_tags =====
        "git_push_tags" => {
            let repo_path = arg_str(&args, "repoPath")?;

    supertool_core::logic::git::git_push_tags(&repo_path, "origin")
            .await
            .map_err(|e| format!("推送标签失败: {}", e))

        },
        // ===== git :: git_clean =====
        "git_clean" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let dry_run = arg_bool(&args, "dryRun");
            let force = arg_bool(&args, "force");
            let include_ignored = arg_bool(&args, "includeIgnored");
            let directories = arg_bool(&args, "directories");

    supertool_core::logic::git::git_clean(&repo_path, dry_run, force, include_ignored, directories)
            .await
            .map_err(|e| format!("清理失败: {}", e))

        },
        // ===== git :: git_delete_remote_branch =====
        "git_delete_remote_branch" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let branch = arg_str(&args, "branch")?;

    supertool_core::logic::git::git_delete_remote_branch(&repo_path, "origin", &branch)
            .await
            .map_err(|e| format!("删除远程分支失败: {}", e))

        },
        // ===== git :: git_checkout_remote_branch =====
        "git_checkout_remote_branch" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let branch = arg_str(&args, "branch")?;

    supertool_core::logic::git::git_checkout_remote_branch(&repo_path, "origin", &branch)
            .await
            .map_err(|e| format!("检出远程分支失败: {}", e))

        },
        // ===== git :: git_submodule_update =====
        "git_submodule_update" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let submodule_path = arg_str(&args, "submodulePath")?;
            let recursive = arg_bool(&args, "recursive");

    supertool_core::logic::git::git_submodule_update(&repo_path, &submodule_path, recursive)
            .await
            .map_err(|e| format!("更新子模块失败: {}", e))

        },
        // ===== git :: git_submodule_update_all =====
        "git_submodule_update_all" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let recursive = arg_bool(&args, "recursive");

    supertool_core::logic::git::git_submodule_update_all(&repo_path, recursive)
            .await
            .map_err(|e| format!("更新子模块失败: {}", e))

        },
        // ===== git :: git_compare_commits =====
        "git_compare_commits" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let commit1 = arg_str(&args, "commit1")?;
            let commit2 = arg_str(&args, "commit2")?;

    supertool_core::logic::git::git_compare_commits(&repo_path, &commit1, &commit2)
            .await
            .map_err(|e| format!("对比提交失败: {}", e))

        },
        // ===== git :: git_create_patch =====
        "git_create_patch" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let commit1 = arg_str(&args, "commit1")?;
            let commit2 = arg_str(&args, "commit2")?;

    supertool_core::logic::git::git_create_patch(&repo_path, &commit1, &commit2)
            .await
            .map_err(|e| format!("创建补丁失败: {}", e))

        },
        // ===== git :: git_apply_patch =====
        "git_apply_patch" => {
            let repo_path = arg_str(&args, "repoPath")?;
            let patch_content = arg_str(&args, "patchContent")?;

    supertool_core::logic::git::git_apply_patch(&repo_path, &patch_content)
            .await
            .map_err(|e| format!("应用补丁失败: {}", e))

        },
        // ===== nginx :: add_nginx_preset =====
        "add_nginx_preset" => {
            let preset = arg_value(&args, "preset");

    let p: supertool_core::db::nginx::NginxPreset =
            serde_json::from_value(preset).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_preset(p).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_preset =====
        "update_nginx_preset" => {
            let preset = arg_value(&args, "preset");

    let p: supertool_core::db::nginx::NginxPreset =
            serde_json::from_value(preset).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_preset(p).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: save_nginx_config_version =====
        "save_nginx_config_version" => {
            let version = arg_value(&args, "version");

    let v: supertool_core::db::nginx::NginxConfigVersion =
            serde_json::from_value(version).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_config_version(v).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_server =====
        "add_nginx_server" => {
            let server = arg_value(&args, "server");

    let s: supertool_core::db::nginx::NginxServer =
            serde_json::from_value(server).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_server(&s).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_server =====
        "update_nginx_server" => {
            let server = arg_value(&args, "server");

    let s: supertool_core::db::nginx::NginxServer =
            serde_json::from_value(server).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_server(&s).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_location =====
        "add_nginx_location" => {
            let location = arg_value(&args, "location");

    let loc: supertool_core::db::nginx::NginxLocation =
            serde_json::from_value(location).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_location(&loc).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_location =====
        "update_nginx_location" => {
            let location = arg_value(&args, "location");

    let loc: supertool_core::db::nginx::NginxLocation =
            serde_json::from_value(location).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_location(&loc).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_upstream =====
        "add_nginx_upstream" => {
            let upstream = arg_value(&args, "upstream");

    let u: supertool_core::db::nginx::NginxUpstream =
            serde_json::from_value(upstream).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_upstream(&u).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_upstream =====
        "update_nginx_upstream" => {
            let upstream = arg_value(&args, "upstream");

    let u: supertool_core::db::nginx::NginxUpstream =
            serde_json::from_value(upstream).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_upstream(&u).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_upstream_server =====
        "add_nginx_upstream_server" => {
            let upstream_server = arg_value(&args, "upstreamServer");

    let us: supertool_core::db::nginx::NginxUpstreamServer =
            serde_json::from_value(upstream_server).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_upstream_server(&us).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_upstream_server =====
        "update_nginx_upstream_server" => {
            let upstream_server = arg_value(&args, "upstreamServer");

    let us: supertool_core::db::nginx::NginxUpstreamServer =
            serde_json::from_value(upstream_server).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_upstream_server(&us).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_http_param =====
        "add_nginx_http_param" => {
            let param = arg_value(&args, "param");

    let p: supertool_core::db::nginx::NginxHttpParam =
            serde_json::from_value(param).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_http_param(&p).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_http_param =====
        "update_nginx_http_param" => {
            let param = arg_value(&args, "param");

    let p: supertool_core::db::nginx::NginxHttpParam =
            serde_json::from_value(param).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_http_param(&p).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_stream =====
        "add_nginx_stream" => {
            let stream = arg_value(&args, "stream");

    let s: supertool_core::db::nginx::NginxStream =
            serde_json::from_value(stream).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_stream(&s).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_stream =====
        "update_nginx_stream" => {
            let stream = arg_value(&args, "stream");

    let s: supertool_core::db::nginx::NginxStream =
            serde_json::from_value(stream).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_stream(&s).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_cert =====
        "add_nginx_cert" => {
            let cert = arg_value(&args, "cert");

    let c: supertool_core::db::nginx::NginxCert =
            serde_json::from_value(cert).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_cert(&c).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_cert =====
        "update_nginx_cert" => {
            let cert = arg_value(&args, "cert");

    let c: supertool_core::db::nginx::NginxCert =
            serde_json::from_value(cert).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_cert(&c).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_template =====
        "add_nginx_template" => {
            let template = arg_value(&args, "template");

    let t: supertool_core::db::nginx::NginxTemplate =
            serde_json::from_value(template).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_template(&t).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_template =====
        "update_nginx_template" => {
            let template = arg_value(&args, "template");

    let t: supertool_core::db::nginx::NginxTemplate =
            serde_json::from_value(template).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_template(&t).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: save_basic_settings =====
        "save_basic_settings" => {
            let preset_id = arg_str(&args, "presetId")?;
            let settings: Vec<Value> = from_args_or_default(&args, "settings");

    let items: Vec<supertool_core::db::nginx::NginxBasicSetting> = settings
            .into_iter()
            .map(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        let result = state.core.save_basic_settings(&preset_id, &items).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_param =====
        "add_nginx_param" => {
            let param = arg_value(&args, "param");

    let p: supertool_core::db::nginx::NginxParam =
            serde_json::from_value(param).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_param(&p).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_param =====
        "update_nginx_param" => {
            let param = arg_value(&args, "param");

    let p: supertool_core::db::nginx::NginxParam =
            serde_json::from_value(param).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_param(&p).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_deny_allow =====
        "add_nginx_deny_allow" => {
            let deny_allow = arg_value(&args, "denyAllow");

    let d: supertool_core::db::nginx::NginxDenyAllow =
            serde_json::from_value(deny_allow).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_deny_allow(&d).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_deny_allow =====
        "update_nginx_deny_allow" => {
            let deny_allow = arg_value(&args, "denyAllow");

    let d: supertool_core::db::nginx::NginxDenyAllow =
            serde_json::from_value(deny_allow).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_deny_allow(&d).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: add_nginx_password =====
        "add_nginx_password" => {
            let password = arg_value(&args, "password");

    let pw: supertool_core::db::nginx::NginxPassword =
            serde_json::from_value(password).map_err(|e| e.to_string())?;
        let result = state.core.add_nginx_password(&pw).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== nginx :: update_nginx_password =====
        "update_nginx_password" => {
            let password = arg_value(&args, "password");

    let pw: supertool_core::db::nginx::NginxPassword =
            serde_json::from_value(password).map_err(|e| e.to_string())?;
        let result = state.core.update_nginx_password(&pw).await?;
        Ok(serde_json::to_value(result).map_err(|e| e.to_string())?)

        },
        // ===== servers :: test_connection =====
        //
        // 这里**必须在 verbatim 层手写**：`test_connection` 的签名是"全部参数可选"
        // （只传 serverId 时由后端从库里取凭据），生成器把它判为无法直通而跳过，
        // generated 层不再收录它。若不在此实现，Web 端会直接报 unknown command。
        //
        // 参数全部可选，两种用法：
        //   1. `{ serverId }` —— 后端自取凭据（**推荐**，明文密码不经过前端）
        //   2. `{ host, port, username, password | sshKeyPath }` —— 未保存的表单测试
        "test_connection" => {
            let host = arg_str_opt(&args, "host").unwrap_or_default();
            let port = args.get("port").and_then(|v| v.as_i64()).unwrap_or(22);
            let username = arg_str_opt(&args, "username").unwrap_or_default();
            let password = arg_str_opt(&args, "password");
            let ssh_key_path = arg_str_opt(&args, "sshKeyPath");
            let server_id = arg_str_opt(&args, "serverId")
                .or_else(|| arg_str_opt(&args, "server_id"))
                .or_else(|| arg_str_opt(&args, "id"))
                .unwrap_or_default();
            let auth_type = arg_str_opt(&args, "authType");

            let params = serde_json::json!({
                // 两个键都给：core 侧兼容读取（历史上只读 id，而 Web 层传 serverId）
                "serverId": server_id,
                "id": server_id,
                "host": host,
                "port": port,
                "username": username,
                "password": password,
                "sshKeyPath": ssh_key_path,
                "authType": auth_type,
            });
            state.core.ssh_test_connection(params).await
        },
        // ===== servers :: sftp_upload_file =====
        "sftp_upload_file" => {
            let server_id = arg_str(&args, "serverId")?;
            let remote_path = arg_str(&args, "remotePath")?;
            let local_path = arg_str(&args, "localPath")?;

    state.core.ensure_ssh_connected(&server_id).await?;
        state.core.sftp_upload_to_remote(&server_id, &local_path, &remote_path)
            .await

        },
        // ===== servers :: sftp_download_file =====
        "sftp_download_file" => {
            let server_id = arg_str(&args, "serverId")?;
            let remote_path = arg_str(&args, "remotePath")?;
            let local_path = arg_str(&args, "localPath")?;

    state.core.ensure_ssh_connected(&server_id).await?;
        state.core.sftp_download_to_local(&server_id, &remote_path, &local_path)
            .await

        },
        // ===== servers :: sftp_upload_folder =====
        "sftp_upload_folder" => {
            let server_id = arg_str(&args, "serverId")?;
            let remote_path = arg_str(&args, "remotePath")?;
            let local_path = arg_str(&args, "localPath")?;

    state.core.ensure_ssh_connected(&server_id).await?;
        state.core.sftp_upload_dir_recursive(&server_id, &local_path, &remote_path)
            .await

        },
        // ===== servers :: sftp_upload_folder_zip =====
        "sftp_upload_folder_zip" => {
            let server_id = arg_str(&args, "serverId")?;
            let local_dir = arg_str(&args, "localDir")?;
            let remote_dir = arg_str(&args, "remoteDir")?;

    state.core.ensure_ssh_connected(&server_id).await?;
        state.core.sftp_upload_dir_as_zip(&server_id, &local_dir, &remote_dir)
            .await

        },
        // ===== servers :: open_sftp_file_editor =====
        "open_sftp_file_editor" => {
            let server_id = arg_str(&args, "serverId")?;
            let file_path = arg_str(&args, "filePath")?;

        state.core.ensure_ssh_connected(&server_id).await?;
        state.core.sftp_download_file(&server_id, &file_path).await

        },
        // ===== core::database :: db_connect =====
        "db_connect" => {
            let config: supertool_core::db_pool::DbConnectionConfig = serde_json::from_value(arg_value(&args, "config")).map_err(|e| format!("解析连接配置失败: {}", e))?;
            supertool_core::commands_database::db_connect(config).await
        },
        // ===== core::database :: db_disconnect =====
        "db_disconnect" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_database::db_disconnect(id).await
        },
        // ===== core::database :: db_query =====
        "db_query" => {
            let id = arg_str(&args, "id")?;
            let sql = arg_str(&args, "sql")?;
            supertool_core::commands_database::db_query(id, sql).await
        },
        // ===== core::database :: db_execute_write =====
        "db_execute_write" => {
            let id = arg_str(&args, "id")?;
            let sql = arg_str(&args, "sql")?;
            supertool_core::commands_database::db_execute_write(id, sql).await
        },
        // ===== core::database :: db_get_tables =====
        "db_get_tables" => {
            let id = arg_str(&args, "id")?;
            let db_name = arg_str(&args, "dbName")?;
            let schema = arg_str_opt(&args, "schema");
            supertool_core::commands_database::db_get_tables(id, db_name, schema).await
        },
        // ===== core::database :: db_get_schemas =====
        "db_get_schemas" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_database::db_get_schemas(id).await
        },
        // ===== core::database :: db_get_databases =====
        "db_get_databases" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_database::db_get_databases(id).await
        },
        // ===== core::database :: db_get_table_structure =====
        "db_get_table_structure" => {
            let id = arg_str(&args, "id")?;
            let db_name = arg_str_opt(&args, "dbName");
            let table = arg_str(&args, "table")?;
            let schema = arg_str_opt(&args, "schema");
            supertool_core::commands_database::db_get_table_structure(id, db_name, table, schema).await
        },
        // ===== core::database :: db_get_table_data =====
        "db_get_table_data" => {
            let id = arg_str(&args, "id")?;
            let db_name = arg_str(&args, "dbName")?;
            let table = arg_str(&args, "table")?;
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let order_by = arg_str_opt(&args, "orderBy");
            let order_dir = arg_str_opt(&args, "orderDir");
            supertool_core::commands_database::db_get_table_data(id, db_name, table, limit, offset, order_by, order_dir).await
        },
        // ===== core::database :: db_get_table_primary_keys =====
        "db_get_table_primary_keys" => {
            let id = arg_str(&args, "id")?;
            let table = arg_str(&args, "table")?;
            let db_name = arg_str(&args, "dbName")?;
            let schema = arg_str_opt(&args, "schema");
            supertool_core::commands_database::db_get_table_primary_keys(id, table, db_name, schema).await
        },
        // ===== core::database :: db_get_views =====
        "db_get_views" => {
            let id = arg_str(&args, "id")?;
            let db_name = arg_str(&args, "dbName")?;
            let schema = arg_str_opt(&args, "schema");
            supertool_core::commands_database::db_get_views(id, db_name, schema).await
        },
        // ===== core::database :: db_get_create_sql =====
        "db_get_create_sql" => {
            let id = arg_str(&args, "id")?;
            let table = arg_str(&args, "table")?;
            let db_name = arg_str(&args, "dbName")?;
            supertool_core::commands_database::db_get_create_sql(id, table, db_name).await
        },
        // ===== core::database :: db_execute_structure_sync =====
        "db_execute_structure_sync" => {
            let id = arg_str(&args, "id")?;
            let sqls: Vec<String> = from_args_or_default(&args, "sqls");
            let targetDbName = arg_str(&args, "targetDbName")?;
            supertool_core::commands_database::db_execute_structure_sync(id, sqls, targetDbName).await
        },
        // ===== core::database :: db_compare_data =====
        "db_compare_data" => {
            let source_id = arg_str(&args, "sourceId")?;
            let target_id = arg_str(&args, "targetId")?;
            let table_name = arg_str(&args, "tableName")?;
            let primary_keys: Vec<String> = from_args_or_default(&args, "primaryKeys");
            let source_db = arg_str(&args, "sourceDb")?;
            let target_db = arg_str(&args, "targetDb")?;
            supertool_core::commands_database::db_compare_data(source_id, target_id, table_name, primary_keys, source_db, target_db).await
        },
        // ===== core::database :: db_execute_data_sync =====
        "db_execute_data_sync" => {
            let params = arg_value(&args, "params");
            supertool_core::commands_database::db_execute_data_sync(params).await
        },
        // ===== core::database :: db_backup_create =====
        "db_backup_create" => {
            let id = arg_str(&args, "id")?;
            let db_name = arg_str(&args, "dbName")?;
            let objects: Vec<Value> = from_args_or_default(&args, "objects");
            supertool_core::commands_database::db_backup_create(id, db_name, objects).await
        },
        // ===== core::database :: db_backup_list =====
        "db_backup_list" => {
            // ★ 键名应为 camelCase `id`（前端 `tauriInvoke('db_backup_list', { id })`
            //   与 Tauri 的 rename_all="camelCase" 都是 `id`）。
            //   原先写 `"Id"` 永远匹配不到；当前 core 里该参数是 `_id`（忽略），
            //   所以没有可见影响，但同样是将来实现时的陷阱。
            let _id = arg_str_opt(&args, "id");
            supertool_core::commands_database::db_backup_list(_id).await
        },
        // ===== core::database :: db_backup_restore =====
        "db_backup_restore" => {
            let id = arg_str(&args, "id")?;
            let file = arg_str(&args, "file")?;
            supertool_core::commands_database::db_backup_restore(id, file).await
        },
        // ===== core::database :: db_backup_delete =====
        "db_backup_delete" => {
            let file = arg_str(&args, "file")?;
            supertool_core::commands_database::db_backup_delete(file).await
        },
        // ===== core::database :: db_redis_databases =====
        "db_redis_databases" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_database::db_redis_databases(id).await
        },
        // ===== core::database :: db_redis_keys =====
        "db_redis_keys" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let pattern = arg_str(&args, "pattern")?;
            supertool_core::commands_database::db_redis_keys(id, db_index, pattern).await
        },
        // ===== core::database :: db_redis_keys_tree =====
        "db_redis_keys_tree" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let pattern = arg_str(&args, "pattern")?;
            let prefix_b64 = arg_str_opt(&args, "prefixB64");
            supertool_core::commands_database::db_redis_keys_tree(id, db_index, pattern, prefix_b64).await
        },
        // ===== core::database :: db_redis_keys_by_type =====
        "db_redis_keys_by_type" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let pattern = arg_str(&args, "pattern")?;
            supertool_core::commands_database::db_redis_keys_by_type(id, db_index, pattern).await
        },
        // ===== core::database :: db_redis_key_info =====
        "db_redis_key_info" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let key = arg_str(&args, "key")?;
            let key_b64 = arg_str_opt(&args, "keyB64");
            supertool_core::commands_database::db_redis_key_info(id, db_index, key, key_b64).await
        },
        // ===== core::database :: db_redis_key_value =====
        "db_redis_key_value" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let key = arg_str(&args, "key")?;
            let key_b64 = arg_str_opt(&args, "keyB64");
            supertool_core::commands_database::db_redis_key_value(id, db_index, key, key_b64).await
        },
        // ===== core::database :: db_redis_set_key =====
        "db_redis_set_key" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let key = arg_str(&args, "key")?;
            let key_b64 = arg_str_opt(&args, "keyB64");
            let value = arg_str(&args, "value")?;
            let ttl = arg_i64(&args, "ttl");
            supertool_core::commands_database::db_redis_set_key(id, db_index, key, key_b64, value, ttl).await
        },
        // ===== core::database :: db_redis_add_key =====
        "db_redis_add_key" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let key_type = arg_str(&args, "keyType")?;
            let key = arg_str(&args, "key")?;
            let value = arg_value(&args, "value");
            supertool_core::commands_database::db_redis_add_key(id, db_index, key_type, key, value).await
        },
        // ===== core::database :: db_redis_delete_key =====
        "db_redis_delete_key" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let key = arg_str(&args, "key")?;
            let key_b64 = arg_str_opt(&args, "keyB64");
            supertool_core::commands_database::db_redis_delete_key(id, db_index, key, key_b64).await
        },
        // ===== core::database :: db_redis_exec =====
        "db_redis_exec" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let command = arg_str(&args, "command")?;
            supertool_core::commands_database::db_redis_exec(id, db_index, command).await
        },
        // ===== core::database :: db_redis_scan_keys =====
        "db_redis_scan_keys" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let pattern = arg_str(&args, "pattern")?;
            let type_filter = arg_str(&args, "typeFilter")?;
            supertool_core::commands_database::db_redis_scan_keys(id, db_index, pattern, type_filter).await
        },
        // ===== core::database :: db_redis_streams =====
        "db_redis_streams" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let pattern = arg_str(&args, "pattern")?;
            supertool_core::commands_database::db_redis_streams(id, db_index, pattern).await
        },
        // ===== core::database :: db_redis_stream_info =====
        "db_redis_stream_info" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            supertool_core::commands_database::db_redis_stream_info(id, db_index, stream).await
        },
        // ===== core::database :: db_redis_stream_messages =====
        "db_redis_stream_messages" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let count = arg_i64(&args, "count");
            let start = arg_str(&args, "start")?;
            let end = arg_str(&args, "end")?;
            supertool_core::commands_database::db_redis_stream_messages(id, db_index, stream, count, start, end).await
        },
        // ===== core::database :: db_redis_stream_add =====
        "db_redis_stream_add" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let data: std::collections::HashMap<String, String> = from_args_or_default(&args, "data");
            supertool_core::commands_database::db_redis_stream_add(id, db_index, stream, data).await
        },
        // ===== core::database :: db_redis_stream_del =====
        "db_redis_stream_del" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let msg_id = arg_str(&args, "msgId")?;
            supertool_core::commands_database::db_redis_stream_del(id, db_index, stream, msg_id).await
        },
        // ===== core::database :: db_redis_stream_delete =====
        "db_redis_stream_delete" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            supertool_core::commands_database::db_redis_stream_delete(id, db_index, stream).await
        },
        // ===== core::database :: db_redis_stream_group_create =====
        "db_redis_stream_group_create" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let group = arg_str(&args, "group")?;
            supertool_core::commands_database::db_redis_stream_group_create(id, db_index, stream, group).await
        },
        // ===== core::database :: db_redis_stream_group_destroy =====
        "db_redis_stream_group_destroy" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let group = arg_str(&args, "group")?;
            supertool_core::commands_database::db_redis_stream_group_destroy(id, db_index, stream, group).await
        },
        // ===== core::database :: db_redis_stream_consumers =====
        "db_redis_stream_consumers" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let group = arg_str(&args, "group")?;
            supertool_core::commands_database::db_redis_stream_consumers(id, db_index, stream, group).await
        },
        // ===== core::database :: db_redis_stream_pending =====
        "db_redis_stream_pending" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let group = arg_str(&args, "group")?;
            supertool_core::commands_database::db_redis_stream_pending(id, db_index, stream, group).await
        },
        // ===== core::database :: db_redis_stream_claim =====
        "db_redis_stream_claim" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let group = arg_str(&args, "group")?;
            let consumer = arg_str(&args, "consumer")?;
            let msg_ids: Vec<String> = from_args_or_default(&args, "msgIds");
            supertool_core::commands_database::db_redis_stream_claim(id, db_index, stream, group, consumer, msg_ids).await
        },
        // ===== core::database :: db_redis_stream_ack =====
        "db_redis_stream_ack" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let group = arg_str(&args, "group")?;
            let msg_ids: Vec<String> = from_args_or_default(&args, "msgIds");
            supertool_core::commands_database::db_redis_stream_ack(id, db_index, stream, group, msg_ids).await
        },
        // ===== core::database :: db_redis_stream_retry =====
        "db_redis_stream_retry" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let group = arg_str(&args, "group")?;
            let consumer = arg_str(&args, "consumer")?;
            let msg_ids: Vec<String> = from_args_or_default(&args, "msgIds");
            supertool_core::commands_database::db_redis_stream_retry(id, db_index, stream, group, consumer, msg_ids).await
        },
        // ===== core::database :: db_redis_stream_trim =====
        "db_redis_stream_trim" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let stream = arg_str(&args, "stream")?;
            let count = arg_i64(&args, "count");
            supertool_core::commands_database::db_redis_stream_trim(id, db_index, stream, count).await
        },
        // ===== core::database :: db_redis_zset_range =====
        "db_redis_zset_range" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let key = arg_str(&args, "key")?;
            let key_b64 = arg_str_opt(&args, "keyB64");
            let start = arg_i64(&args, "start");
            let stop = arg_i64(&args, "stop");
            supertool_core::commands_database::db_redis_zset_range(id, db_index, key, key_b64, start, stop).await
        },
        // ===== core::database :: db_redis_zset_remove =====
        "db_redis_zset_remove" => {
            let id = arg_str(&args, "id")?;
            let db_index = arg_i64(&args, "dbIndex");
            let key = arg_str(&args, "key")?;
            let key_b64 = arg_str_opt(&args, "keyB64");
            let members: Vec<String> = from_args_or_default(&args, "members");
            supertool_core::commands_database::db_redis_zset_remove(id, db_index, key, key_b64, members).await
        },
        // ===== core::database :: db_insert_table_row =====
        "db_insert_table_row" => {
            let id = arg_str(&args, "id")?;
            let table_name = arg_str(&args, "tableName")?;
            let values_json = arg_value(&args, "valuesJson");
            let db_name = arg_str_opt(&args, "dbName");
            supertool_core::commands_database::db_insert_table_row(id, table_name, values_json, db_name).await
        },
        // ===== core::database :: db_update_table_row =====
        "db_update_table_row" => {
            let id = arg_str(&args, "id")?;
            let table_name = arg_str(&args, "tableName")?;
            let primary_key_json = arg_value(&args, "primaryKeyJson");
            let values_json = arg_value(&args, "valuesJson");
            let db_name = arg_str_opt(&args, "dbName");
            supertool_core::commands_database::db_update_table_row(id, table_name, primary_key_json, values_json, db_name).await
        },
        // ===== core::database :: db_delete_table_row =====
        "db_delete_table_row" => {
            let id = arg_str(&args, "id")?;
            let table_name = arg_str(&args, "tableName")?;
            let primary_key_json = arg_value(&args, "primaryKeyJson");
            let db_name = arg_str_opt(&args, "dbName");
            supertool_core::commands_database::db_delete_table_row(id, table_name, primary_key_json, db_name).await
        },
        // ===== core::database :: db_get_table_data_filtered =====
        "db_get_table_data_filtered" => {
            let id = arg_str(&args, "id")?;
            let db_name = arg_str(&args, "dbName")?;
            let table_name = arg_str(&args, "tableName")?;
            let filters_json = arg_value(&args, "filtersJson");
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let sort_column = arg_str_opt(&args, "sortColumn");
            let sort_dir = arg_str_opt(&args, "sortDir");
            supertool_core::commands_database::db_get_table_data_filtered(id, db_name, table_name, filters_json, limit, offset, sort_column, sort_dir).await
        },
        // ===== core::database :: db_test =====
        "db_test" => {
            let config: supertool_core::db_pool::DbConnectionConfig = serde_json::from_value(arg_value(&args, "config")).map_err(|e| format!("解析连接配置失败: {}", e))?;
            supertool_core::commands_database::db_test(config).await
        },
        // ===== core::es :: es_cluster_health =====
        "es_cluster_health" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_es::es_cluster_health(id).await
        },
        // ===== core::es :: es_nodes =====
        "es_nodes" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_es::es_nodes(id).await
        },
        // ===== core::es :: es_cluster_stats =====
        "es_cluster_stats" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_es::es_cluster_stats(id).await
        },
        // ===== core::es :: es_list_indices =====
        "es_list_indices" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_es::es_list_indices(id).await
        },
        // ===== core::es :: es_index_info =====
        "es_index_info" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            supertool_core::commands_es::es_index_info(id, index).await
        },
        // ===== core::es :: es_index_mapping =====
        "es_index_mapping" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            supertool_core::commands_es::es_index_mapping(id, index).await
        },
        // ===== core::es :: es_create_index =====
        "es_create_index" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            let body: Option<Value> = args.get("body").cloned();
            supertool_core::commands_es::es_create_index(id, index, body).await
        },
        // ===== core::es :: es_update_index_settings =====
        "es_update_index_settings" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            let settings = arg_value(&args, "settings");
            supertool_core::commands_es::es_update_index_settings(id, index, settings).await
        },
        // ===== core::es :: es_delete_index =====
        "es_delete_index" => {
            let id = arg_str(&args, "id")?;
            let indices = arg_str(&args, "indices")?;
            supertool_core::commands_es::es_delete_index(id, indices).await
        },
        // ===== core::es :: es_aliases =====
        "es_aliases" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_es::es_aliases(id).await
        },
        // ===== core::es :: es_update_aliases =====
        "es_update_aliases" => {
            let id = arg_str(&args, "id")?;
            let actions = arg_value(&args, "actions");
            supertool_core::commands_es::es_update_aliases(id, actions).await
        },
        // ===== core::es :: es_reindex =====
        "es_reindex" => {
            let id = arg_str(&args, "id")?;
            let source = arg_str(&args, "source")?;
            let dest = arg_str(&args, "dest")?;
            supertool_core::commands_es::es_reindex(id, source, dest).await
        },
        // ===== core::es :: es_search =====
        "es_search" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            let body = arg_value(&args, "body");
            let from = args.get("from").and_then(|v| v.as_u64());
            let size = args.get("size").and_then(|v| v.as_u64());
            supertool_core::commands_es::es_search(id, index, body, from, size).await
        },
        // ===== core::es :: es_get_document =====
        "es_get_document" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            let doc_id = arg_str(&args, "docId")?;
            supertool_core::commands_es::es_get_document(id, index, doc_id).await
        },
        // ===== core::es :: es_index_document =====
        "es_index_document" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            let doc_id = arg_str_opt(&args, "docId");
            let body = arg_value(&args, "body");
            supertool_core::commands_es::es_index_document(id, index, doc_id, body).await
        },
        // ===== core::es :: es_update_document =====
        "es_update_document" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            let doc_id = arg_str(&args, "docId")?;
            let body = arg_value(&args, "body");
            supertool_core::commands_es::es_update_document(id, index, doc_id, body).await
        },
        // ===== core::es :: es_delete_document =====
        "es_delete_document" => {
            let id = arg_str(&args, "id")?;
            let index = arg_str(&args, "index")?;
            let doc_id = arg_str(&args, "docId")?;
            supertool_core::commands_es::es_delete_document(id, index, doc_id).await
        },
        // ===== core::cicd :: get_cicd_configs_core =====
        "get_cicd_configs" => {
            supertool_core::commands_cicd::get_cicd_configs_core(&state.core).await
        },
        // ===== core::cicd :: get_cicd_config_by_id_core =====
        "get_cicd_config_by_id" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_cicd::get_cicd_config_by_id_core(&state.core, id).await
        },
        // ===== core::cicd :: get_cicd_groups_core =====
        "get_cicd_groups" => {
            supertool_core::commands_cicd::get_cicd_groups_core(&state.core).await
        },
        // ===== core::cicd :: get_deploy_logs_core =====
        "get_deploy_logs" => {
            let config_id = arg_str(&args, "configId")?;
            let limit = args.get("limit").and_then(|v| v.as_i64());
            supertool_core::commands_cicd::get_deploy_logs_core(&state.core, config_id, limit).await
        },
        // ===== core::cicd :: get_all_deploy_logs_core =====
        "get_all_deploy_logs" => {
            let limit = args.get("limit").and_then(|v| v.as_i64());
            supertool_core::commands_cicd::get_all_deploy_logs_core(&state.core, limit).await
        },
        // ===== core::cicd :: read_log_file_core =====
        "read_log_file" => {
            let file_path = arg_str(&args, "filePath")?;
            supertool_core::commands_cicd::read_log_file_core(file_path).await
        },
        // ===== core::cicd :: save_deploy_module_core =====
        "save_deploy_module" => {
            let module = arg_value(&args, "module");
            supertool_core::commands_cicd::save_deploy_module_core(&state.core, module).await
        },
        // ===== core::cicd :: update_deploy_module_core =====
        "update_deploy_module" => {
            let module = arg_value(&args, "module");
            supertool_core::commands_cicd::update_deploy_module_core(&state.core, module).await
        },
        // ===== core::cicd :: delete_deploy_module_core =====
        "delete_deploy_module" => {
            let module_id = arg_str(&args, "moduleId")?;
            supertool_core::commands_cicd::delete_deploy_module_core(&state.core, module_id).await
        },
        // ===== core::cicd :: scan_project_modules_core =====
        "scan_project_modules" => {
            let project_path = arg_str(&args, "projectPath")?;
            supertool_core::commands_cicd::scan_project_modules_core(project_path).await
        },
        // ===== core::cicd :: get_deploy_step_logs_core =====
        "get_deploy_step_logs" => {
            let deploy_log_id = arg_str(&args, "deployLogId")?;
            supertool_core::commands_cicd::get_deploy_step_logs_core(&state.core, deploy_log_id).await
        },
        // ===== core::alert :: get_email_config_core =====
        "get_email_config" => {
            serde_json::to_value(supertool_core::commands_alert::get_email_config_core(&state.core).await?).map_err(|e| e.to_string())
        },
        // ===== core::alert :: get_alert_services_core =====
        "get_alert_services" => {
            serde_json::to_value(supertool_core::commands_alert::get_alert_services_core(&state.core).await?).map_err(|e| e.to_string())
        },
        // ===== core::alert :: delete_alert_service_core =====
        "delete_alert_service" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(supertool_core::commands_alert::delete_alert_service_core(&state.core, id).await?).map_err(|e| e.to_string())
        },
        // ===== core::alert :: get_alert_resources_core =====
        "get_alert_resources" => {
            serde_json::to_value(supertool_core::commands_alert::get_alert_resources_core(&state.core).await?).map_err(|e| e.to_string())
        },
        // ===== core::alert :: delete_alert_resource_core =====
        "delete_alert_resource" => {
            let id = arg_str(&args, "id")?;
            serde_json::to_value(supertool_core::commands_alert::delete_alert_resource_core(&state.core, id).await?).map_err(|e| e.to_string())
        },
        // ===== core::alert :: get_alert_history_core =====
        "get_alert_history" => {
            serde_json::to_value(supertool_core::commands_alert::get_alert_history_core(&state.core).await?).map_err(|e| e.to_string())
        },
        // ===== core::git_sync :: git_sync_status_core =====
        "git_sync_status" => {
            supertool_core::commands_git_sync::git_sync_status_core(&state.core).await
        },
        // ===== core::git_sync :: git_sync_configure_core =====
        "git_sync_configure" => {
            let params = arg_value(&args, "params");
            supertool_core::commands_git_sync::git_sync_configure_core(&state.core, params).await
        },
        // ===== core::git_sync :: git_sync_init_core =====
        "git_sync_init" => {
            supertool_core::commands_git_sync::git_sync_init_core(&state.core).await
        },
        // ===== core::git_sync :: git_sync_pull_core =====
        "git_sync_pull" => {
            supertool_core::commands_git_sync::git_sync_pull_core(&state.core).await
        },
        // ===== core::git_sync :: git_sync_push_core =====
        "git_sync_push" => {
            supertool_core::commands_git_sync::git_sync_push_core(&state.core).await
        },
        // ===== 数据目录（Web 补）=====
        //
        // 备份页的「数据目录」区读它；未注册时该区报
        // 「Web 端暂未实现命令: get_data_dir」（2026-10-14 实测）。
        //
        // 行为对齐 Tauri 的 `commands::settings::get_data_dir`：
        // 读 `~/.supertool_dir` 判断是否自定义，返回同一组字段
        // （注意它自带 `success`，前端 `tauriCall` 解包后直接读 `path`）。
        // `~/.supertool_dir` 是**本机**配置，浏览器场景下由服务端主机决定，
        // 语义仍然成立（Web 版就跑在那台主机上）。
        "get_data_dir" => {
            let resolve = supertool_core::logic::data_dir::resolve_data_dir;
            let home = dirs::home_dir().ok_or_else(|| "无法获取用户主目录".to_string())?;
            let config_file = home.join(".supertool_dir");
            let default_path = home.join(".supertool").to_string_lossy().to_string();
            let (current_path, is_custom) = match std::fs::read_to_string(&config_file) {
                Ok(content) if !content.trim().is_empty() => (content.trim().to_string(), true),
                _ => (resolve().to_string_lossy().to_string(), false),
            };
            Ok(serde_json::json!({
                "success": true,
                "path": current_path,
                "isCustom": is_custom,
                "defaultPath": default_path,
            }))
        },
        // ===== core::data_backup :: export_all_data_core =====
        //
        // `pathStr` 必须是**可选**的：前端 `exportAllData()` 不传参数
        // （`tauriInvoke('export_all_data')`），因为桌面端由
        // `commands/data_backup.rs` 弹**原生保存文件对话框**让用户选路径 ——
        // 浏览器没有这个能力。
        // 原先这里用 `arg_str(...)?` 强制要求 pathStr →
        // Web 点「完整备份」必然报 `missing param: pathStr`（2026-10-14 实测）。
        // 缺省时回退到「数据目录/默认备份名」，与桌面端对话框的默认文件名一致。
        "export_all_data" => {
            let path_str = match args.get("pathStr").and_then(|v| v.as_str()) {
                Some(p) if !p.trim().is_empty() => p.to_string(),
                _ => {
                    let dir = supertool_core::logic::data_dir::resolve_data_dir();
                    dir.join(supertool_core::commands_data_backup::backup_default_name())
                        .to_string_lossy()
                        .to_string()
                }
            };
            supertool_core::commands_data_backup::export_all_data_core(&state.core, &path_str).await
        },
        // ===== core::data_backup :: import_json_core =====
        "import_json" => {
            let path_str = arg_str(&args, "pathStr")?;
            let import_mode = arg_str_opt(&args, "importMode");
            supertool_core::commands_data_backup::import_json_core(&state.core, &path_str, import_mode).await
        },
        // ===== core::data_backup :: import_all_data_core =====
        "import_all_data" => {
            let data = arg_value(&args, "data");
            let mode = arg_str(&args, "mode")?;
            supertool_core::commands_data_backup::import_all_data_core(&state.core, data, mode).await
        },
        // ===== core::data_backup :: get_app_path_core =====
        "get_app_path" => {
            supertool_core::commands_data_backup::get_app_path_core(&state.core).await
        },
        // ===== core::data_backup :: export_csv_core =====
        "export_csv" => {
            supertool_core::commands_data_backup::export_csv_core(&state.core).await
        },
        // ===== core::logs :: get_log_presets_core =====
        "get_log_presets" => {
            supertool_core::commands_logs::get_log_presets_core(&state.core).await
        },
        // ===== core::logs :: add_log_preset_core =====
        "add_log_preset" => {
            let preset = arg_value(&args, "preset");
            supertool_core::commands_logs::add_log_preset_core(&state.core, preset).await
        },
        // ===== core::logs :: update_log_preset_core =====
        "update_log_preset" => {
            let id = arg_str(&args, "id")?;
            let updates = arg_value(&args, "updates");
            supertool_core::commands_logs::update_log_preset_core(&state.core, id, updates).await
        },
        // ===== core::logs :: delete_log_preset_core =====
        "delete_log_preset" => {
            let id = arg_str(&args, "id")?;
            supertool_core::commands_logs::delete_log_preset_core(&state.core, id).await
        },
        // ===== core::logs :: log_search_core =====
        "log_search" => {
            let preset_id = arg_str(&args, "presetId")?;
            let keyword = arg_str(&args, "keyword")?;
            let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let date = arg_str_opt(&args, "date");
            let days = args.get("days").and_then(|v| v.as_u64());
            let regex = args.get("regex").and_then(|v| v.as_bool());
            supertool_core::commands_logs::log_search_core(&state.core, preset_id, keyword, lines, date, days, regex).await
        },
        // ===== core::logs :: log_tail_core =====
        "log_tail" => {
            let preset_id = arg_str(&args, "presetId")?;
            let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            supertool_core::commands_logs::log_tail_core(&state.core, preset_id, lines).await
        },
        // ===== core::logs :: logs_load_more_core =====
        "logs_load_more" => {
            let stream_id = arg_str(&args, "streamId")?;
            let preset_id = arg_str(&args, "presetId")?;
            let current_count = args.get("currentCount").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let batch_size = args.get("batchSize").and_then(|v| v.as_u64()).map(|v| v as usize);
            supertool_core::commands_logs::logs_load_more_core(&state.core, stream_id, preset_id, current_count, batch_size).await
        },
        // ===== core::logs :: log_context_core =====
        "log_context" => {
            let preset_id = arg_str(&args, "presetId")?;
            let server_id = arg_str(&args, "serverId")?;
            let line_num = args.get("lineNum").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let context_lines = args.get("contextLines").and_then(|v| v.as_u64()).map(|v| v as usize);
            supertool_core::commands_logs::log_context_core(&state.core, preset_id, server_id, line_num, context_lines).await
        },
        // ===== core::logs :: logs_stop_stream_core =====
        "logs_stop_stream" => {
            let stream_id = arg_str(&args, "streamId")?;
            supertool_core::commands_logs::logs_stop_stream_core(stream_id).await
        },
        // ===== core::logs :: read_log_cache_file_core =====
        "read_log_cache_file" => {
            let path = arg_str(&args, "path")?;
            serde_json::to_value(supertool_core::commands_logs::read_log_cache_file_core(path).await?).map_err(|e| e.to_string())
        },
        // ===== 磁盘清理 =====
        //
        // 这 7 个命令此前只在 Tauri 注册，Web 端全部报
        // 「Web 端暂未实现命令」—— 磁盘清理页在浏览器里完全不可用
        // （2026-10-14 实测：`get_disk_info` / `get_cache_paths` 均失败）。
        //
        // 此前误判为"桌面独占"，实际它依赖的是**服务端主机的文件系统**，
        // 而 Web 版就跑在那台主机上，语义与桌面端一致。
        //
        // ★ 安全前提：`delete_items` 的路径护栏在 core 的
        //   `delete_items_impl` 内（经 `validate_delete_path`），属**汇聚点**校验
        //   （CLAUDE.md 第 19 条），所以从 Web 进来同样受保护 ——
        //   不必、也不应该在 dispatch 层重复一遍。
        //   参数名对齐前端 `DiskCleaner.vue` 的调用（path / limit / minSize / paths）。
        "get_disk_info" => serde_json::to_value(
            supertool_core::logic::disk_cleaner::get_disk_info(),
        )
        .map_err(|e| e.to_string()),
        "get_cache_paths" => serde_json::to_value(
            supertool_core::logic::disk_cleaner::get_cache_paths(),
        )
        .map_err(|e| e.to_string()),
        "get_home_dir" => Ok(serde_json::json!(
            supertool_core::logic::disk_cleaner::get_home_dir()
        )),
        "scan_directory" => {
            let path = arg_str(&args, "path")?;
            serde_json::to_value(supertool_core::logic::disk_cleaner::scan_directory(path))
                .map_err(|e| e.to_string())
        }
        "scan_by_category" => {
            let path = arg_str(&args, "path")?;
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as u32;
            serde_json::to_value(supertool_core::logic::disk_cleaner::scan_by_category(
                path, limit,
            ))
            .map_err(|e| e.to_string())
        }
        "find_duplicates" => {
            let path = arg_str(&args, "path")?;
            let min_size = args.get("minSize").and_then(|v| v.as_u64()).unwrap_or(1024 * 1024);
            serde_json::to_value(supertool_core::logic::disk_cleaner::find_duplicates(
                path, min_size,
            ))
            .map_err(|e| e.to_string())
        }
        // 删除：护栏在 core（见上方说明），此处只做参数解析与 JSON 转换。
        "delete_items" => {
            let paths: Vec<String> = serde_json::from_value(arg_value(&args, "paths"))
                .map_err(|e| format!("paths 参数格式错误: {}", e))?;
            serde_json::to_value(supertool_core::logic::disk_cleaner::delete_items(paths))
                .map_err(|e| e.to_string())
        }
            _ => return Err(NOT_FOUND.into()),
        }
    }
    .await;
    match result {
        Err(e) if e == NOT_FOUND => None,
        other => Some(other),
    }
}

#[cfg(test)]
mod dispatch_optional_param_tests {
    //! 前端「不传参数」调用的命令，dispatch 分支**不得强制要求**该参数。
    //!
    //! ## 回归背景（2026-10-14 浏览器实测）
    //!
    //! `export_all_data` 的 web 分支写的是 `arg_str(&args, "pathStr")?` ——
    //! 强制要求路径。但前端
    //!
    //! ```ts
    //! exportAllData: async () => { const res = await tauriInvoke('export_all_data') }
    //! ```
    //!
    //! **一个参数都不传**，因为桌面端由 `commands/data_backup.rs` 弹
    //! **原生保存文件对话框**让用户选路径 —— 浏览器没有这个能力。
    //!
    //! 结果：Web 点「完整备份」必然报 `missing param: pathStr`。
    //!
    //! 修法：缺省时回退到「数据目录 / 默认备份名」，
    //! 与桌面端对话框的默认文件名保持一致。
    //!
    //! ## 本测试锁什么
    //!
    //! 源码级：`export_all_data` 分支里**不得**对 `pathStr` 用 `?` 强解。
    //! （行为验证在 `tests_optional_param_behaviour` 里用真实调用完成。）

    /// 取**去掉注释**后的源码文本。
    ///
    /// ⚠️ 必须先剥注释：本模块的说明文字里会引用**错误写法**作为反例
    /// （如 `arg_str(&args, "pathStr")?`），不剥就会匹配到自己的注释而自锁 ——
    /// 我第一版就因此得到「测试失败但代码明明已修好」的假告警。
    /// （本会话在 `TableName` 那条上也踩过同一个坑。）
    fn verbatim_code() -> String {
        let raw = include_str!("dispatch_verbatim.rs");
        // ⚠️ 两处必须处理，否则会自锁（都实际踩过）：
        //  ① `include_str!` 会**把本测试模块自己也包含进来** ——
        //     不截断的话，`src.find("\"export_all_data\" =>")` 会先命中
        //     本文件里的断言文本，而不是真正的 dispatch 分支。
        //  ② 说明性注释里引用了错误写法作为反例，必须剥掉。
        let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
        raw[..end]
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn export_all_data_does_not_require_path_str() {
        let owned = verbatim_code();
        let src: &str = &owned;
        // 找到该分支的开头
        let start = src
            .find("\"export_all_data\" =>")
            .expect("未找到 export_all_data 分支");
        // 取分支体（到下一个 `},` 之前的合理长度）
        // 取**该分支自身**的范围：到下一个 `=>` 分支开头为止。
        // 不能用固定长度窗口 —— 我第一版用 1200 字符，
        // 结果越过 `export_all_data` 落进了紧随其后的 `import_json`
        // （后者**本就该**要求 pathStr），于是误报"仍未修复"。
        let after = &src[start + 20..];
        let end_rel = after
            .find("\n            \"")
            .or_else(|| after.find("\n        \""))
            .unwrap_or(after.len());
        let body = &src[start..start + 20 + end_rel];
        assert!(
            !body.contains("arg_str(&args, \"pathStr\")?"),
            "export_all_data 不得强制要求 pathStr —— 前端 exportAllData() 不传任何参数，\n\
             桌面端是弹原生保存对话框选路径，Web 必须回退到默认路径。\n\
             强制要求会让「完整备份」必然报 missing param: pathStr。"
        );
        // 必须仍然**读取**该参数（显式传路径时应当尊重）
        assert!(
            body.contains("pathStr"),
            "export_all_data 仍应支持显式传入 pathStr（调用方可指定导出位置）"
        );
    }

    /// 同样检查其它「前端不传参」的命令有没有同类问题。
    #[test]
    fn no_zero_arg_frontend_call_is_forced_in_dispatch() {
        let owned = verbatim_code();
        let src: &str = &owned;
        // 前端不传参的调用（人工核对过的一小批，新增时补进来）
        let zero_arg_cmds = ["export_all_data", "get_data_dir"];
        let mut problems = Vec::new();
        for cmd in zero_arg_cmds {
            if let Some(start) = src.find(&format!("\"{}\" =>", cmd)) {
                // 同样按分支边界截取，避免越界到下一个命令
                let after = &src[start + 20..];
                let end_rel = after
                    .find("\n            \"")
                    .or_else(|| after.find("\n        \""))
                    .unwrap_or(after.len());
                let body = &src[start..start + 20 + end_rel];
                // 该分支里若出现任何 `arg_str(&args, "...")?`，说明强制要参数
                if body.contains("arg_str(&args,") && body.contains(")?") {
                    // 允许显式参数但不得用 `?` 强解
                    let forced = body.contains("arg_str(&args, \"pathStr\")?")
                        || body.contains("arg_str(&args, \"path\")?");
                    if forced {
                        problems.push(cmd.to_string());
                    }
                }
            }
        }
        assert!(
            problems.is_empty(),
            "以下命令前端不传参数，但 dispatch 强制要求：{:?}",
            problems
        );
    }
}

#[cfg(test)]
mod disk_cleaner_web_tests {
    //! 磁盘清理在 Web 端的**可达性**与**删除护栏**。
    //!
    //! ## 背景（2026-10-14）
    //!
    //! 这 7 个命令原先只在 Tauri 注册，Web 全部报
    //! 「Web 端暂未实现命令」—— 磁盘清理页在浏览器里完全不可用。
    //! 此前被误判为"桌面独占"，其实它依赖的是**服务端主机的文件系统**，
    //! 而 Web 版就跑在那台主机上，语义一致。
    //!
    //! ## 为什么删除护栏不必在 dispatch 层重复
    //!
    //! CLAUDE.md 第 19 条：护栏要下移到**汇聚点**。
    //! `delete_items_impl`（core）内部已调 `validate_delete_path`，
    //! 所有调用方（Tauri / Web / CLI）自动受保护。
    //! 本测试正是要证明：**从 Web 这条路进来，护栏确实生效**。

    use super::*;

    /// 危险路径必须被 core 的护栏拒绝，且**拒绝理由出自护栏**。
    ///
    /// 断言理由文本而非仅断言失败 —— 否则"/etc 删除失败"可能只是
    /// 系统权限拦下的，换个环境（root/Linux）就会真的删掉
    /// （CLAUDE.md 第 18 条记录的假通过）。
    #[test]
    fn dangerous_paths_are_rejected_by_the_guard_not_by_permissions() {
        let dangerous = [
            "",
            "/",
            "//",
            "/etc",
            "/usr",
            "/var",
            "/tmp/../etc",
            "relative/path",
        ];
        for p in dangerous {
            let r = supertool_core::logic::disk_cleaner::delete_items(vec![p.to_string()]);
            assert!(
                !r.failed.is_empty(),
                "路径 {:?} 应被拒绝，但 failed 为空（可能真的删了！）",
                p
            );
            let reason = &r.failed[0].1;
            assert!(
                reason.contains("拒绝删除"),
                "路径 {:?} 的失败理由应出自**护栏**（含「拒绝删除」），\
                 而不是碰巧因系统权限失败；实际理由: {}",
                p,
                reason
            );
        }
    }

    /// 反向：安全路径必须真的能删（证明护栏不是"一律拒绝"）。
    #[test]
    fn safe_path_is_actually_deleted() {
        let base = std::env::temp_dir().join(format!(
            "dc_probe_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let child = base.join("sub");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::write(child.join("f.txt"), b"x").unwrap();

        let r = supertool_core::logic::disk_cleaner::delete_items(vec![
            child.to_string_lossy().to_string()
        ]);
        assert!(
            r.failed.is_empty(),
            "安全路径应能删除，却被拒: {:?}",
            r.failed
        );
        assert!(!child.exists(), "目录应已被真的删除");
        assert!(base.exists(), "不应误删父目录");

        let _ = std::fs::remove_dir_all(&base);
    }

    /// 源码级：这 7 个命令必须出现在 Web 的 dispatch 里。
    #[test]
    fn disk_cleaner_commands_are_registered_for_web() {
        let raw = include_str!("dispatch_verbatim.rs");
        // 截断测试模块自身（include_str! 会包含本模块，否则自匹配）
        let end = raw.find("#[cfg(test)]").unwrap_or(raw.len());
        let code = &raw[..end];
        for cmd in [
            "get_disk_info",
            "get_cache_paths",
            "get_home_dir",
            "scan_directory",
            "scan_by_category",
            "find_duplicates",
            "delete_items",
        ] {
            assert!(
                code.contains(&format!("\"{}\" =>", cmd)),
                "{} 必须在 Web dispatch 中注册（否则磁盘清理页在浏览器里不可用）",
                cmd
            );
        }
    }
}
