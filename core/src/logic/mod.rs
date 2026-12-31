pub mod cicd_deploy;
pub mod disk_cleaner;
pub mod log_stream;
/// Core Service — 共享业务逻辑层
///
/// Tauri commands 和 CLI 都通过这一层操作数据库和服务。
/// 保证 CLI 和 GUI 走同一套代码路径，行为 100% 一致。
pub mod data_dir;
/// LocalSend 协议 v2.2 数据结构（与手机 LocalSend App 互通）
pub mod localsend_protocol;
/// LocalSend 服务端（UDP 发现 + 会话管理）
pub mod localsend;
/// LocalSend 发送侧的传输失败诊断（纯逻辑：错误链摊平 + 可执行结论）
pub mod localsend_transport;
pub mod git;
pub mod log_sanitizer;
pub mod nginx;
pub mod nginx_acme;
pub mod nginx_aux;
pub mod nginx_generator;
pub mod nginx_parser;

/// 局域网/IM 相关目录的占用统计与安全清理（纯逻辑，目录可注入便于测试）
/// 局域网待重发队列的调度逻辑（纯数据结构，可精确构造时间轴做测试）
pub mod ssh;
pub mod pty_stream;
// WireGuard 依赖 Unix 的 TUN 设备与 SCM_RIGHTS fd 传递，Windows 上不可移植。
// 非 Unix 平台用 stub 提供同名 API（编译可用、功能明确报错）。
#[cfg(unix)]
pub mod wireguard;
#[cfg(not(unix))]
#[path = "wireguard_stub.rs"]
pub mod wireguard;
// WireGuard 隧道依赖 SCM_RIGHTS 传 fd、libc::read/fcntl、boringtun 的 Unix TUN，
// 在 Windows 上不可移植（Windows 版一直因此编不过）。这里按平台门控：
// 非 Unix 平台用 `wireguard_tunnel_stub` 提供同名 API，编译可用但功能明确返回错误。
#[cfg(unix)]
pub mod wireguard_tunnel;
#[cfg(not(unix))]
#[path = "wireguard_tunnel_stub.rs"]
pub mod wireguard_tunnel;

// 拆分后的模块
pub mod accounting;
pub mod ai_provider;
pub mod alert;
pub mod backup;
pub mod cicd_data;
pub mod cicd_sync;
pub mod cicd_tools;
pub mod db_connections;
pub mod sql_safety;
pub mod file_ops;
pub mod log_presets;
pub mod mfa;
pub mod user_totp;
pub mod notes;
pub mod project;
pub mod server;
pub mod settings;
pub mod ssh_guard;
pub mod ssh_ops;
pub mod todo;
pub mod weekly;
pub mod assistant_llm;
pub mod assistant_model_ops;
pub mod assistant_skills_ops;
pub mod audit;
pub mod assistant_sessions;

use crate::db::{ApiResponse, Database};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// CoreService 持有数据库连接和加密密钥
pub struct CoreService {
    db: Arc<Mutex<Database>>,
    ssh: Arc<ssh::SshService>,
    app_dir: PathBuf,
}

impl Clone for CoreService {
    fn clone(&self) -> Self {
        Self {
            db: self.db.clone(),
            ssh: self.ssh.clone(),
            app_dir: self.app_dir.clone(),
        }
    }
}

impl CoreService {
    pub fn new(db: Database, app_dir: PathBuf) -> Self {
        // 加载用户自定义加密密钥到全局缓存（幂等：已加载则跳过）。
        //
        // 密钥加载下沉到这里，任何入口（GUI / stool CLI / MCP 服务）只要构造
        // CoreService 就自动生效，无需各自记得调用。曾经只在 tauri/main.rs 调用
        // load_custom_key_sync，导致 stool CLI 的密钥缓存恒为 None、try_decrypt_password
        // 回退内置默认密钥解不开更换后的密文，SSH 等用密文当密码 → 认证失败。
        //
        // cfg(test) 下不自动加载：单测通过 set_custom_key_for_test 注入可控密钥做
        // 加解密 round-trip，若 new 每次都读真实数据目录的 .encryption_key，会把开发机
        // 密钥塞进缓存、污染「默认密钥」假设（2026-09-01 曾因测试密钥写盘导致真实密文
        // 全部解不开）。生产路径不受影响。
        #[cfg(not(test))]
        crate::encryption::load_custom_key_once();

        Self {
            db: Arc::new(Mutex::new(db)),
            ssh: Arc::new(ssh::SshService::new()),
            app_dir,
        }
    }

    /// 获取 SSH 服务引用
    #[allow(dead_code)]
    pub fn ssh(&self) -> &ssh::SshService {
        &self.ssh
    }

    /// 应用数据根目录（部署日志等落盘位置的父目录）
    pub fn app_dir(&self) -> &std::path::Path {
        &self.app_dir
    }

    /// 获取数据库连接（仅内部可信调用方使用）
    pub fn db(&self) -> &Arc<Mutex<Database>> {
        &self.db
    }

    /// 克隆 SSH 服务 Arc（用于 spawn_blocking）
    #[allow(dead_code)]
    pub fn clone_ssh(&self) -> Arc<ssh::SshService> {
        Arc::clone(&self.ssh)
    }

    /// 获取数据库连接（只读）
    pub fn db_read<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> T) -> Result<T, String> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let result = f(db.conn());
        log::debug!("[CoreService] db_read completed");
        Ok(result)
    }

    /// 获取数据库连接（可写）
    pub fn db_write<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> T) -> Result<T, String> {
        let t0 = std::time::Instant::now();
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let result = f(db.conn());
        let elapsed = t0.elapsed().as_millis();
        log::debug!("[CoreService] db_write completed in {}ms", elapsed);
        Ok(result)
    }

    /// 在事务中执行多个数据库写操作，自动提交或回滚
    /// 闭包返回 Err 时自动回滚。返回结构与 db_write 一致（外层 String 为系统错误，内层为业务错误）
    pub fn db_write_tx<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String>) -> Result<Result<T, String>, String> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let conn = db.conn();
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        match f(conn) {
            Ok(result) => {
                if let Err(e) = conn.execute_batch("COMMIT") {
                    let _ = conn.execute_batch("ROLLBACK");
                    return Err(e.to_string());
                }
                Ok(Ok(result))
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                log::warn!("[CoreService] db_write_tx rolled back: {}", e);
                Ok(Err(e))
            }
        }
    }

    /// 获取数据库的可变引用（锁保护）
    fn with_db<F, T>(&self, f: F) -> T
    where
        F: FnOnce(&mut Database) -> T,
    {
        let mut db = self.db.lock().unwrap();
        f(&mut db)
    }

    // ============ Todos ============

    // ============ SSH 包装方法 ============

    /// 在 spawn_blocking 线程池中执行 SSH 操作，避免阻塞 async 运行时
    async fn run_ssh_blocking<F, T>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce(&crate::logic::ssh::SshService) -> Result<T, String> + Send + 'static,
        T: Send + 'static,
    {
        let ssh = self.ssh.clone();
        tokio::task::spawn_blocking(move || f(&ssh))
            .await
            .map_err(|e| format!("SSH 操作失败: {}", e))?
    }

    /// 带重试的 SSH 操作（连接断开时自动重连一次）
    async fn run_ssh_with_retry<F, T>(&self, server_id: &str, f: F) -> Result<T, String>
    where
        F: Fn(&crate::logic::ssh::SshService) -> Result<T, String> + Send + Sync + 'static,
        T: Send + 'static,
    {
        let sid = server_id.to_string();
        let ssh = self.ssh.clone();
        let f = std::sync::Arc::new(f);
        let f2 = f.clone();
        let result = tokio::task::spawn_blocking(move || f(&ssh))
            .await
            .map_err(|e| format!("SSH 操作失败: {}", e))?;

        match result {
            Ok(v) => Ok(v),
            Err(e)
                if e.contains("连接")
                    || e.contains("未连接")
                    || e.contains("通道")
                    || e.contains("broken")
                    || e.contains("Broken")
                    || e.contains("reset")
                    || e.contains("Reset")
                    || e.contains("socket")
                    || e.contains("Socket")
                    || e.contains("timeout")
                    || e.contains("Timed")
                    || e.contains("refused")
                    || e.contains("eof")
                    || e.contains("EOF")
                    || e.contains("write")
                    || e.contains("Write")
                    || e.contains("closed")
                    || e.contains("Closed")
                    || e.contains("dead")
                    || e.contains("Dead") =>
            {
                log::warn!("[SSH] Operation failed for {}, retrying: {}", server_id, e);
                let ssh2 = self.ssh.clone();
                let sid2 = sid.clone();
                let server = self.with_db(|db| {
                    db.conn()
                        .query_row(
                            "SELECT * FROM servers WHERE id = ?1",
                            rusqlite::params![sid2],
                            |row| {
                                Ok(serde_json::json!({
                                    "id": row.get::<_, String>("id")?,
                                    "name": row.get::<_, String>("name")?,
                                    "host": row.get::<_, String>("host")?,
                                    "port": row.get::<_, i64>("port")?,
                                    "username": row.get::<_, String>("username")?,
                                    "password": row.get::<_, Option<String>>("password")?,
                                    "sshKeyPath": row.get::<_, Option<String>>("sshKeyPath")?,
                                }))
                            },
                        )
                        .map_err(|e| e.to_string())
                });
                if let Ok(s) = server {
                    let raw_password = s
                        .get("password")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let password =
                        raw_password.map(|pw| crate::encryption::try_decrypt_password(&pw));
                    let ssh_config = crate::logic::ssh::SshServerConfig {
                        id: sid.clone(),
                        name: s["name"].as_str().unwrap_or("").to_string(),
                        host: s["host"].as_str().unwrap_or("").to_string(),
                        port: s["port"].as_u64().unwrap_or(22) as u32,
                        username: s["username"].as_str().unwrap_or("").to_string(),
                        password,
                        ssh_key_path: s
                            .get("sshKeyPath")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string()),
                    };
                    ssh2.disconnect(&sid);
                    if let Err(re) = ssh2.connect(&ssh_config) {
                        return Err(format!("重连失败: {}", re));
                    }
                    let ssh3 = self.ssh.clone();
                    tokio::task::spawn_blocking(move || f2(&ssh3))
                        .await
                        .map_err(|e| format!("SSH 操作失败: {}", e))?
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        }
    }

    pub async fn git_status(&self, repo_path: &str) -> Result<Value, String> {
        git::git_status(repo_path).await
    }
    pub async fn git_log(&self, repo_path: &str, limit: Option<usize>) -> Result<Value, String> {
        git::git_log(repo_path, limit).await
    }
    pub async fn git_branches(&self, repo_path: &str) -> Result<Value, String> {
        git::git_branches(repo_path).await
    }
    pub async fn git_current_branch(&self, repo_path: &str) -> Result<Value, String> {
        git::git_current_branch(repo_path).await
    }
    pub async fn git_diff(&self, repo_path: &str, file: Option<&str>) -> Result<Value, String> {
        git::git_diff(repo_path, file).await
    }
    pub async fn git_commit_diff(&self, repo_path: &str, hash: &str) -> Result<Value, String> {
        git::git_commit_diff(repo_path, hash).await
    }
    pub async fn git_commit(
        &self,
        repo_path: &str,
        msg: &str,
        files: Option<&[&str]>,
    ) -> Result<Value, String> {
        // CoreService 层（CLI 入口）不提供 signoff/no_verify，GUI 走 tauri command 传入
        git::git_commit(repo_path, msg, files, false, false).await
    }
    pub async fn git_add(&self, repo_path: &str, files: &[&str]) -> Result<Value, String> {
        git::git_add(repo_path, files).await
    }
    pub async fn git_reset(&self, repo_path: &str, file: Option<&str>) -> Result<Value, String> {
        git::git_reset(repo_path, file).await
    }
    pub async fn git_checkout(&self, repo_path: &str, branch: &str) -> Result<Value, String> {
        git::git_checkout(repo_path, branch).await
    }
    pub async fn git_create_branch(
        &self,
        repo_path: &str,
        name: &str,
        from: Option<&str>,
    ) -> Result<Value, String> {
        git::git_create_branch(repo_path, name, from).await
    }
    pub async fn git_delete_branch(
        &self,
        repo_path: &str,
        name: &str,
        force: bool,
    ) -> Result<Value, String> {
        git::git_delete_branch(repo_path, name, force).await
    }
    pub async fn git_merge(&self, repo_path: &str, branch: &str) -> Result<Value, String> {
        git::git_merge(repo_path, branch).await
    }
    pub async fn git_pull(&self, repo_path: &str) -> Result<Value, String> {
        git::git_pull(repo_path).await
    }
    pub async fn git_push(&self, repo_path: &str) -> Result<Value, String> {
        git::git_push(repo_path).await
    }
    pub async fn git_discard_changes(&self, repo_path: &str, file: &str) -> Result<Value, String> {
        git::git_discard_changes(repo_path, file).await
    }
    pub async fn git_fetch(&self, repo_path: &str, remote: Option<&str>) -> Result<Value, String> {
        git::git_fetch(repo_path, remote).await
    }
    pub async fn git_force_push(&self, repo_path: &str) -> Result<Value, String> {
        git::git_force_push(repo_path).await
    }
    pub async fn git_push_tags(&self, repo_path: &str, remote: &str) -> Result<Value, String> {
        git::git_push_tags(repo_path, remote).await
    }
    pub async fn git_delete_remote_branch(
        &self,
        repo_path: &str,
        remote: &str,
        branch: &str,
    ) -> Result<Value, String> {
        git::git_delete_remote_branch(repo_path, remote, branch).await
    }
    pub async fn git_unpushed_commits(&self, repo_path: &str) -> Result<Value, String> {
        git::git_unpushed_commits(repo_path).await
    }
    pub async fn git_incoming_commits(&self, repo_path: &str) -> Result<Value, String> {
        git::git_incoming_commits(repo_path).await
    }
    pub async fn git_checkout_remote_branch(
        &self,
        repo_path: &str,
        remote: &str,
        branch: &str,
    ) -> Result<Value, String> {
        git::git_checkout_remote_branch(repo_path, remote, branch).await
    }
    pub async fn git_rename_branch(
        &self,
        repo_path: &str,
        old: &str,
        new: &str,
    ) -> Result<Value, String> {
        git::git_rename_branch(repo_path, old, new).await
    }
    pub async fn git_stash_save(
        &self,
        repo_path: &str,
        msg: Option<&str>,
        untracked: bool,
        keep: bool,
    ) -> Result<Value, String> {
        git::git_stash_save(repo_path, msg, untracked, keep).await
    }
    pub async fn git_stash_list(&self, repo_path: &str) -> Result<Value, String> {
        git::git_stash_list(repo_path).await
    }
    pub async fn git_stash_apply(
        &self,
        repo_path: &str,
        stash: Option<&str>,
    ) -> Result<Value, String> {
        git::git_stash_apply(repo_path, stash).await
    }
    pub async fn git_stash_pop(
        &self,
        repo_path: &str,
        stash: Option<&str>,
    ) -> Result<Value, String> {
        git::git_stash_pop(repo_path, stash).await
    }
    pub async fn git_stash_drop(
        &self,
        repo_path: &str,
        stash: Option<&str>,
    ) -> Result<Value, String> {
        git::git_stash_drop(repo_path, stash).await
    }
    pub async fn git_stash_show(
        &self,
        repo_path: &str,
        stash: Option<&str>,
    ) -> Result<Value, String> {
        git::git_stash_show(repo_path, stash).await
    }
    pub async fn git_cherry_pick(
        &self,
        repo_path: &str,
        hash: &str,
        no_commit: bool,
    ) -> Result<Value, String> {
        git::git_cherry_pick(repo_path, hash, no_commit).await
    }
    pub async fn git_revert(
        &self,
        repo_path: &str,
        hash: &str,
        no_commit: bool,
    ) -> Result<Value, String> {
        git::git_revert(repo_path, hash, no_commit).await
    }
    pub async fn git_list_tags(&self, repo_path: &str) -> Result<Value, String> {
        git::git_list_tags(repo_path).await
    }
    pub async fn git_create_tag(
        &self,
        repo_path: &str,
        name: &str,
        msg: Option<&str>,
        force: bool,
    ) -> Result<Value, String> {
        git::git_create_tag(repo_path, name, msg, force).await
    }
    pub async fn git_delete_tag(&self, repo_path: &str, name: &str) -> Result<Value, String> {
        git::git_delete_tag(repo_path, name).await
    }
    pub async fn git_file_history(
        &self,
        repo_path: &str,
        file: &str,
        limit: Option<usize>,
    ) -> Result<Value, String> {
        git::git_file_history(repo_path, file, limit).await
    }
    pub async fn git_compare_branches(
        &self,
        repo_path: &str,
        target: &str,
        source: Option<&str>,
    ) -> Result<Value, String> {
        git::git_compare_branches(repo_path, target, source).await
    }
    pub async fn git_rebase(
        &self,
        repo_path: &str,
        target: &str,
        onto: Option<&str>,
    ) -> Result<Value, String> {
        git::git_rebase(repo_path, target, onto).await
    }
    pub async fn git_rebase_abort(&self, repo_path: &str) -> Result<Value, String> {
        git::git_rebase_abort(repo_path).await
    }
    pub async fn git_rebase_continue(&self, repo_path: &str) -> Result<Value, String> {
        git::git_rebase_continue(repo_path).await
    }
    pub async fn git_rebase_interactive(
        &self,
        repo_path: &str,
        base_commit: &str,
        operations: Vec<Value>,
    ) -> Result<Value, String> {
        git::git_rebase_interactive(repo_path, base_commit, operations).await
    }
    pub async fn git_rebase_todo_list(
        &self,
        repo_path: &str,
        base_commit: &str,
    ) -> Result<Value, String> {
        git::git_rebase_todo_list(repo_path, base_commit).await
    }
    pub async fn git_file_blame(&self, repo_path: &str, file: &str) -> Result<Value, String> {
        git::git_file_blame(repo_path, file).await
    }
    pub async fn git_conflict_files(&self, repo_path: &str) -> Result<Value, String> {
        git::git_conflict_files(repo_path).await
    }
    pub async fn git_accept_conflict(
        &self,
        repo_path: &str,
        file: &str,
        strategy: &str,
    ) -> Result<Value, String> {
        git::git_accept_conflict(repo_path, file, strategy).await
    }
    pub async fn git_amend_commit(&self, repo_path: &str, msg: &str) -> Result<Value, String> {
        git::git_amend_commit(repo_path, msg).await
    }
    pub async fn git_reset_to_commit(
        &self,
        repo_path: &str,
        hash: &str,
        mode: &str,
    ) -> Result<Value, String> {
        git::git_reset_to_commit(repo_path, hash, mode).await
    }
    pub async fn git_changed_files(
        &self,
        repo_path: &str,
        c1: &str,
        c2: Option<&str>,
    ) -> Result<Value, String> {
        git::git_changed_files(repo_path, c1, c2).await
    }
    pub async fn git_file_at_revision(
        &self,
        repo_path: &str,
        file: &str,
        rev: &str,
    ) -> Result<Value, String> {
        git::git_file_at_revision(repo_path, file, rev).await
    }
    pub async fn git_clean(
        &self,
        repo_path: &str,
        dry: bool,
        force: bool,
        include_ignored: bool,
        directories: bool,
    ) -> Result<Value, String> {
        git::git_clean(repo_path, dry, force, include_ignored, directories).await
    }
    pub async fn git_remotes(&self, repo_path: &str) -> Result<Value, String> {
        git::git_remotes(repo_path).await
    }
    pub async fn git_add_remote(
        &self,
        repo_path: &str,
        name: &str,
        url: &str,
    ) -> Result<Value, String> {
        git::git_add_remote(repo_path, name, url).await
    }
    pub async fn git_remove_remote(&self, repo_path: &str, name: &str) -> Result<Value, String> {
        git::git_remove_remote(repo_path, name).await
    }
    pub async fn git_set_remote_url(
        &self,
        repo_path: &str,
        name: &str,
        url: &str,
    ) -> Result<Value, String> {
        git::git_set_remote_url(repo_path, name, url).await
    }
    pub async fn git_undo_last_commit(&self, repo_path: &str) -> Result<Value, String> {
        git::git_undo_last_commit(repo_path).await
    }
    pub async fn git_submodules(&self, repo_path: &str) -> Result<Value, String> {
        git::git_submodules(repo_path).await
    }
    pub async fn git_submodule_list(&self, repo_path: &str) -> Result<Value, String> {
        git::git_submodule_list(repo_path).await
    }
    pub async fn git_submodule_init(
        &self,
        repo_path: &str,
        recursive: bool,
    ) -> Result<Value, String> {
        git::git_submodule_init(repo_path, recursive).await
    }
    pub async fn git_submodule_update(
        &self,
        repo_path: &str,
        path: &str,
        recursive: bool,
    ) -> Result<Value, String> {
        git::git_submodule_update(repo_path, path, recursive).await
    }
    pub async fn git_submodule_update_all(
        &self,
        repo_path: &str,
        recursive: bool,
    ) -> Result<Value, String> {
        git::git_submodule_update_all(repo_path, recursive).await
    }
    pub async fn git_compare_commits(
        &self,
        repo_path: &str,
        c1: &str,
        c2: &str,
    ) -> Result<Value, String> {
        git::git_compare_commits(repo_path, c1, c2).await
    }
    pub async fn git_create_patch(
        &self,
        repo_path: &str,
        c1: &str,
        c2: &str,
    ) -> Result<Value, String> {
        git::git_create_patch(repo_path, c1, c2).await
    }
    pub async fn git_apply_patch(&self, repo_path: &str, patch: &str) -> Result<Value, String> {
        git::git_apply_patch(repo_path, patch).await
    }
    pub async fn git_exec(&self, repo_path: &str, args: &[&str]) -> Result<Value, String> {
        git::git_exec(repo_path, args).await
    }

    // 部署执行已统一到 core::commands_cicd::deploy_core（CLI / GUI / Web / MCP 共用一份实现）。
    // 原有的 cicd_deploy / cicd_deploy_with_branch / cicd_deploy_with_events / cicd_deploy_inner
    // 是一份未下沉的并行实现，缺少多环境覆盖、并发队列与进度事件，已删除以免行为漂移。

    pub async fn cicd_cancel_deploy(&self, deploy_log_id: &str) -> Result<Value, String> {
        let deploy_log = self
            .db_read(|conn| {
                crate::db::cicd::get_deploy_log_by_id(conn, deploy_log_id)
                    .map_err(|e| e.to_string())
            })??
            .ok_or("部署记录不存在")?;

        if deploy_log.status != "running" && deploy_log.status != "pending" {
            return Ok(json!({
                "success": false,
                "error": format!("当前状态 ({}) 不允许取消", deploy_log.status)
            }));
        }

        let end_time = chrono::Utc::now().to_rfc3339();
        let updated_log = crate::db::cicd::DeployLog {
            id: deploy_log.id.clone(),
            config_id: deploy_log.config_id.clone(),
            status: "cancelled".to_string(),
            start_time: deploy_log.start_time.clone(),
            end_time: Some(end_time),
            error_message: deploy_log.error_message,
            progress: deploy_log.progress,
            triggered_by: deploy_log.triggered_by.clone(),
            created_at: deploy_log.created_at.clone(),
            log_file_path: deploy_log.log_file_path,
            artifact_paths: deploy_log.artifact_paths,
            environment: deploy_log.environment.clone(),
        };

        self.db_write(|conn| {
            crate::db::cicd::update_deploy_log(conn, &updated_log).expect("db error");
        })?;

        Ok(json!({
            "success": true,
            "message": "部署已取消"
        }))
    }

    /// 扫描项目模块树（Maven `<modules>` / 子目录 pom.xml / NPM package.json）。
    /// 返回 `{"success": bool, "modules": [...], "error"?: "..."}`。
    pub fn scan_project_modules(&self, project_path: &str) -> Value {
        crate::logic::cicd_tools::scan_project_modules(project_path)
    }

    /// 检测本机可用的构建工具版本（java/maven/node/npm/pnpm/yarn/gradle）。
    pub fn detect_tools(&self) -> HashMap<String, crate::logic::cicd_tools::ToolDetectionResult> {
        crate::logic::cicd_tools::detect_tools_impl()
    }

    /// 检测本机构建工具的可执行路径（用于回填 CICD 配置的 JAVA_HOME / MAVEN_HOME / NODE_HOME 等）。
    pub fn detect_tool_paths(&self) -> crate::logic::cicd_tools::ToolPaths {
        crate::logic::cicd_tools::detect_tool_paths_impl()
    }

    /// 扫描 SDKMAN 和 NVM 目录，返回所有可安装/已安装的版本列表。
    /// 用于 CICD 编辑器的 SDK 版本选择下拉框。
    pub fn detect_sdk_versions(&self) -> Value {
        crate::logic::cicd_tools::detect_sdk_versions_impl()
    }

    /// 插入一个新模块：module 应包含 configId / moduleName / modulePath / 可选构建字段。
    /// 用于 CICD 编辑器不整存整取地新增一行模块。
    pub fn cicd_add_deploy_module(&self, module: Value) -> Result<Value, String> {
        use crate::db::cicd::{DeployModule, add_deploy_module};
        let now = chrono::Utc::now().to_rfc3339();
        let mut dm: DeployModule = serde_json::from_value(module)
            .map_err(|e| format!("解析模块失败: {}", e))?;
        if dm.id.is_empty() { dm.id = uuid::Uuid::new_v4().to_string(); }
        dm.created_at = now.clone();
        dm.updated_at = now;
        let result = self.db_write(move |conn| add_deploy_module(conn, &dm).map_err(|e| e.to_string()))??;
        serde_json::to_value(&result).map_err(|e| e.to_string())
    }

    pub fn cicd_update_deploy_module(&self, module: Value) -> Result<Value, String> {
        use crate::db::cicd::{DeployModule, update_deploy_module};
        let now = chrono::Utc::now().to_rfc3339();
        let mut dm: DeployModule = serde_json::from_value(module)
            .map_err(|e| format!("解析模块失败: {}", e))?;
        dm.updated_at = now;
        let result = self.db_write(move |conn| update_deploy_module(conn, &dm).map_err(|e| e.to_string()))??;
        serde_json::to_value(&result).map_err(|e| e.to_string())
    }

    pub fn cicd_delete_deploy_module(&self, module_id: &str) -> Result<Value, String> {
        use crate::db::cicd::delete_deploy_module;
        let id = module_id.to_string();
        let _ = self.db_write(move |conn| delete_deploy_module(conn, &id).map_err(|e| e.to_string()))??;
        Ok(json!({"success": true}))
    }

    pub async fn cicd_rollback(&self, config_id: &str, log_id: &str) -> Result<Value, String> {
        let _deploy_log = self
            .db_read(|conn| {
                crate::db::cicd::get_deploy_log_by_id(conn, log_id).map_err(|e| e.to_string())
            })??
            .ok_or("部署记录不存在")?;

        let cicd_config = self
            .db_read(|conn| {
                crate::db::cicd::get_cicd_config_by_config_id(conn, config_id)
                    .map_err(|e| e.to_string())
            })??
            .ok_or("CI/CD 配置不存在")?;

        // Parse servers from config JSON
        let mut rollback_errors: Vec<String> = Vec::new();
        if let Some(ref servers_str) = cicd_config.servers {
            if let Ok(servers) = serde_json::from_str::<Vec<serde_json::Value>>(servers_str) {
                for server_val in &servers {
                    let host = server_val
                        .get("host")
                        .or_else(|| server_val.get("serverId"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if host.is_empty() {
                        continue;
                    }

                    // Query full server config from servers table
                    let server = match self.db_read(|conn| {
                        conn.query_row(
                            "SELECT * FROM servers WHERE id = ? OR host = ?",
                            rusqlite::params![host, host],
                            crate::db::servers::row_to_server,
                        )
                    }) {
                        Ok(Ok(s)) => s,
                        _ => {
                            rollback_errors.push(format!("{}: 服务器不存在", host));
                            continue;
                        }
                    };

                    let port = server.port as u16;
                    let username = server.username.clone();
                    let password = server
                        .password
                        .clone()
                        .map(|pw| crate::encryption::try_decrypt_password(&pw));
                    let private_key = server.ssh_key_path.clone();

                    // Execute restart script via SSH
                    if let Err(e) = self.cicd_execute_remote_restart(
                        &host,
                        port,
                        &username,
                        password.as_deref(),
                        private_key.as_deref(),
                        &cicd_config.restart_script,
                    ) {
                        log::error!("[rollback] {}:{} restart failed: {}", host, port, e);
                        rollback_errors.push(format!("{}:{} → {}", host, port, e));
                    } else {
                        log::info!("[rollback] {}:{} restart successful", host, port);
                    }
                }
            } else {
                rollback_errors.push("服务器配置解析失败".to_string());
            }
        } else {
            rollback_errors.push("未配置部署服务器".to_string());
        }

        // Record rollback in deploy_logs（deploy_history 表已废弃，见 cicd_tables.rs）。
        // 先读原 log 再改，避免整行 UPDATE 覆盖 startTime/logFilePath 等字段。
        // 原终态 status/errorMessage 保留（CLI History 按 failed 过滤不丢记录），
        // 回滚结果以 "rolled-back:<结果>" 前缀追加到 errorMessage，UI 可识别
        let now = chrono::Utc::now().to_rfc3339();
        let rollback_mark = if rollback_errors.is_empty() {
            format!("rolled-back:success at {}", now)
        } else {
            format!(
                "rolled-back:partial ({}) at {}",
                rollback_errors.join("; "),
                now
            )
        };
        let _ = self.db_write(|conn| -> Result<(), String> {
            let existing = crate::db::cicd::get_deploy_log_by_id(conn, log_id)
                .map_err(|e| e.to_string())?
                .ok_or("部署记录不存在")?;
            let mut updated = existing;
            updated.error_message = match updated.error_message.take() {
                Some(prev) if !prev.is_empty() => Some(format!("{} | {}", prev, rollback_mark)),
                _ => Some(rollback_mark),
            };
            crate::db::cicd::update_deploy_log(conn, &updated)
                .map(|_| ())
                .map_err(|e| e.to_string())
        });

        Ok(json!({
            "success": rollback_errors.is_empty(),
            "status": if rollback_errors.is_empty() { "rollback-success" } else { "rollback-partial" },
            "errors": rollback_errors,
        }))
    }

    fn cicd_execute_remote_restart(
        &self,
        host: &str,
        port: u16,
        username: &str,
        password: Option<&str>,
        private_key: Option<&str>,
        restart_script: &str,
    ) -> Result<(), String> {
        use ssh2::Session;
        use std::net::TcpStream;

        let addr = format!("{}:{}", host, port);
        let tcp = TcpStream::connect(&addr).map_err(|e| format!("连接 {} 失败: {}", addr, e))?;

        let mut sess = Session::new().map_err(|e| format!("创建 SSH session 失败: {}", e))?;
        sess.set_tcp_stream(tcp);
        sess.handshake()
            .map_err(|e| format!("SSH 握手失败: {}", e))?;

        if let Some(key_path) = private_key {
            sess.userauth_pubkey_file(username, None, std::path::Path::new(key_path), password)
                .map_err(|e| format!("SSH 密钥认证失败: {}", e))?;
        } else if let Some(pw) = password {
            sess.userauth_password(username, pw)
                .map_err(|e| format!("SSH 密码认证失败: {}", e))?;
        } else {
            return Err("缺少认证信息".to_string());
        }

        let cmd = format!("cd / && nohup {} > /dev/null 2>&1 &", restart_script);
        let mut channel = sess
            .channel_session()
            .map_err(|e| format!("创建 SSH channel 失败: {}", e))?;
        channel
            .exec(&cmd)
            .map_err(|e| format!("执行重启命令失败: {}", e))?;
        channel.wait_close().ok();

        Ok(())
    }

    // ============ Git Repo CRUD ============

    pub fn get_all_git_repos(&self) -> Result<ApiResponse<Vec<crate::db::git_repo::GitRepo>>, String> {
        Ok(self.with_db(|db| -> Result<ApiResponse<Vec<crate::db::git_repo::GitRepo>>, String> {
            let repos = crate::db::git_repo::get_all(db.conn()).map_err(|e| e.to_string())?;
            Ok(ApiResponse::ok(repos))
        })?)
    }

    pub fn add_git_repo(
        &self,
        name: &str,
        path: &str,
        remote: Option<&str>,
        branch: Option<&str>,
    ) -> Result<ApiResponse<()>, String> {
        let id = format!("gr_{}", uuid::Uuid::new_v4().simple());
        let name = name.to_string();
        let path = path.to_string();
        let remote = remote.map(|s| s.to_string());
        let branch = branch.map(|s| s.to_string());
        self.db_write(move |conn| {
            crate::db::git_repo::add(
                conn, &id, &name, &path, remote.as_deref(), branch.as_deref(),
            )
            .map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(()))
    }

    pub fn update_git_repo(
        &self,
        id: &str,
        name: &str,
        path: &str,
        remote: Option<&str>,
        branch: Option<&str>,
    ) -> Result<ApiResponse<()>, String> {
        let id = id.to_string();
        let name = name.to_string();
        let path = path.to_string();
        let remote = remote.map(|s| s.to_string());
        let branch = branch.map(|s| s.to_string());
        self.db_write(move |conn| {
            crate::db::git_repo::update(
                conn, &id, &name, &path, remote.as_deref(), branch.as_deref(),
            )
            .map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(()))
    }

    pub fn delete_git_repo(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let id = id.to_string();
        self.db_write(move |conn| crate::db::git_repo::delete(conn, &id).map_err(|e| e.to_string()))??;
        Ok(ApiResponse::ok(()))
    }

    // ============ CICD CRUD ============

    pub fn get_all_cicd_configs(&self) -> Result<ApiResponse<Vec<crate::db::cicd::CicdConfig>>, String> {
        Ok(self.with_db(|db| -> Result<ApiResponse<Vec<crate::db::cicd::CicdConfig>>, String> {
            let configs = crate::db::cicd::get_all_cicd_configs(db.conn()).map_err(|e| e.to_string())?;
            Ok(ApiResponse::ok(configs))
        })?)
    }

    pub fn add_cicd_config(
        &self,
        name: &str,
        deploy_branch: &str,
        deploy_path: &str,
        restart_script: &str,
    ) -> Result<ApiResponse<()>, String> {
        let id = format!("cicd_{}", uuid::Uuid::new_v4().simple());
        let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let config = crate::db::cicd::CicdConfig {
            id,
            name: name.to_string(),
            deploy_branch: deploy_branch.to_string(),
            maven_settings: None,
            maven_profile: String::new(),
            deploy_path: deploy_path.to_string(),
            lib_separate: false,
            restart_script: restart_script.to_string(),
            health_check_url: None,
            health_check_timeout: 30,
            created_at: now.clone(),
            updated_at: now,
            build_tool: None,
            build_command: None,
            build_path: None,
            repo_url: None,
            local_path: None,
            npm_script: None,
            npm_custom_script: None,
            servers: None,
            group_name: String::new(),
            last_deployed_at: None,
            parent_build_mode: false,
            parent_build_path: String::new(),
            requires_approval: false,
            java_home: None,
            node_home: None,
            maven_home: None,
            npm_home: None,
            pnpm_home: None,
            yarn_home: None,
            build_mode: "maven".to_string(),
            git_repo_id: None,
            environments: None,
            incremental_upload: true,
            health_check_retries: 3,
            output_path: None,
            lib_filter_rules: None,
        };
        self.db_write(move |conn| crate::db::cicd::add_cicd_config(conn, &config).map_err(|e| e.to_string()))??;
        Ok(ApiResponse::ok(()))
    }

    pub fn update_cicd_config(
        &self,
        id: &str,
        name: &str,
    ) -> Result<ApiResponse<()>, String> {
        let id = id.to_string();
        let name = name.to_string();
        self.db_write(move |conn| {
            // Partial update: just update name for now
            let now = chrono::Utc::now().to_rfc3339();
            conn.execute(
                "UPDATE cicd_configs SET name = ?1, updatedAt = ?2 WHERE id = ?3",
                rusqlite::params![name, now, id],
            ).map_err(|e| e.to_string())?;
            Ok::<_, String>(())
        })??;
        Ok(ApiResponse::ok(()))
    }

    pub fn delete_cicd_config(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let id = id.to_string();
        self.db_write(move |conn| crate::db::cicd::delete_cicd_config(conn, &id).map_err(|e| e.to_string()))??;
        Ok(ApiResponse::ok(()))
    }

    /// 供 Lite 原生向导使用：按调用方给出的完整 CicdConfig 字段原样持久化，
    /// 不做 `sanitize_cicd_config_conditional` 条件清理，保证 custom buildCommand /
    /// parentBuildPath / outputPath 等用户显式填写字段不被静默丢弃。
    /// 新增方法，不影响既有 `save_cicd_config_full` / Tauri / Web 行为。
    pub fn save_cicd_config_exact(&self, mut json: serde_json::Value) -> Result<ApiResponse<crate::db::cicd::CicdConfig>, String> {
        use crate::db::cicd::CicdConfig;
        let modules: Vec<serde_json::Value> = json.get("modules")
            .and_then(|v| v.as_array()).cloned().unwrap_or_default();
        if let Some(obj) = json.as_object_mut() { obj.remove("modules"); }
        if let Some(servers) = json.get("servers") {
            if servers.is_array() {
                json["servers"] = Value::String(serde_json::to_string(servers).unwrap_or_else(|_| "[]".into()));
            }
        }
        let mut config: CicdConfig = serde_json::from_value(json).map_err(|e| format!("配置反序列化失败: {}", e))?;
        let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
        config.updated_at = now.clone();
        let exists = if config.id.is_empty() { false } else {
            let id = config.id.clone();
            self.db_read(|conn| crate::db::cicd::get_cicd_config_by_config_id(conn, &id).unwrap_or(None))?.is_some()
        };
        if !exists {
            if config.id.is_empty() { config.id = format!("cicd_{}", uuid::Uuid::new_v4().simple()); }
            config.created_at = now.clone();
            let cfg = config.clone();
            self.db_write(move |conn| -> Result<(), String> {
                crate::db::cicd::add_cicd_config(conn, &cfg).map_err(|e| e.to_string())?;
                Ok(())
            })??;
        } else {
            let cfg = config.clone();
            self.db_write(move |conn| -> Result<(), String> {
                crate::db::cicd::update_cicd_config(conn, &cfg).map_err(|e| e.to_string())?;
                Ok(())
            })??;
        }
        let id = config.id.clone();
        let modules_json = modules;
        let now_m = now.clone();
        let id_m = id.clone();
        self.db_write(move |conn| -> Result<(), String> {
            conn.execute("DELETE FROM deploy_modules WHERE configId = ?1", rusqlite::params![&id_m])
                .map_err(|e| e.to_string())?;
            for (i, m) in modules_json.iter().enumerate() {
                let module = crate::db::cicd::DeployModule {
                    id: format!("dm_{}", uuid::Uuid::new_v4().simple()),
                    config_id: id_m.clone(),
                    module_name: m.get("moduleName").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    module_path: m.get("modulePath").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    build_path: m.get("buildPath").and_then(|v| v.as_str()).map(str::to_string),
                    build_command: m.get("buildCommand").and_then(|v| v.as_str()).map(str::to_string),
                    build_tool: m.get("buildTool").and_then(|v| v.as_str()).map(str::to_string),
                    output_path: m.get("outputPath").and_then(|v| v.as_str()).map(str::to_string),
                    artifact_name: m.get("artifactName").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    artifact_type: m.get("artifactType").and_then(|v| v.as_str()).map(str::to_string),
                    lib_filter_rules: m.get("libFilterRules").and_then(|v| v.as_str()).map(str::to_string),
                    deploy_order: (i + 1) as i64,
                    deploy_path: m.get("deployPath").and_then(|v| v.as_str()).map(str::to_string),
                    enabled: m.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                    created_at: now_m.clone(),
                    updated_at: now_m.clone(),
                };
                crate::db::cicd::add_deploy_module(conn, &module).map_err(|e| e.to_string())?;
            }
            Ok(())
        })??;
        let saved = self.db_read(|conn| crate::db::cicd::get_cicd_config_by_config_id(conn, &id).unwrap_or(None))?;
        Ok(ApiResponse::ok(saved.unwrap_or(config)))
    }

    pub fn save_cicd_config_full(
        &self,
        mut json: serde_json::Value,
    ) -> Result<ApiResponse<crate::db::cicd::CicdConfig>, String> {
        use crate::db::cicd::CicdConfig;

        // 1. servers: 数组 → JSON 字符串（数据库存的是 TEXT）
        if let Some(servers) = json.get("servers") {
            if servers.is_array() {
                let s = serde_json::to_string(servers).unwrap_or_else(|_| "[]".to_string());
                json["servers"] = Value::String(s);
            }
        }

        // 2. Extract modules before deserializing config
        let modules: Vec<serde_json::Value> = json.get("modules")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        // Remove modules from json so it doesn't interfere with CicdConfig deserialization
        if let Some(obj) = json.as_object_mut() {
            obj.remove("modules");
        }

        // Normalize empty strings to null for Option<String> fields
        if let Some(obj) = json.as_object_mut() {
            // 只规范化 Option<String> 字段：mavenProfile / parentBuildPath 在 CicdConfig 里是
            // 非 Option 的 String，置 null 会让 serde 直接报「invalid type: null, expected a string」
            // （CLI/MCP 保存不带 profile 的配置必然踩中），它们的「未设置」形态本来就是空串。
            let empty_to_null = ["mavenSettings","repoUrl","localPath","gitRepoId",
                "buildCommand","buildPath","npmScript","npmCustomScript","healthCheckUrl",
                "mavenHome","javaHome","npmHome","nodeHome","pnpmHome","yarnHome",
                "buildTool","servers"];
            for field in &empty_to_null {
                if let Some(v) = obj.get(*field) {
                    if v.as_str().map(|s| s.is_empty()).unwrap_or(false) {
                        obj[*field] = serde_json::Value::Null;
                    }
                }
            }
        }

        let mut config: CicdConfig = serde_json::from_value(json).map_err(|e| format!("配置反序列化失败: {}", e))?;
        // 保存前兜底清理条件字段（按构建工具/部署模式），防止 UI 未展示的残留值污染后续逻辑
        crate::db::cicd::sanitize_cicd_config_conditional(&mut config);
        let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let now2 = now.clone();
        config.updated_at = now.clone();

        let exists = if config.id.is_empty() { false } else {
            let id = config.id.clone();
            self.db_read(|conn| crate::db::cicd::get_cicd_config_by_config_id(conn, &id).unwrap_or(None))?.is_some()
        };

        if !exists {
            if config.id.is_empty() {
                config.id = format!("cicd_{}", uuid::Uuid::new_v4().simple());
            }
            config.created_at = now2;
            let cfg = config.clone();
            self.db_write(move |conn| -> Result<(), String> {
                crate::db::cicd::add_cicd_config(conn, &cfg).map_err(|e| e.to_string())?;
                Ok(())
            })??;
        } else {
            let cfg = config.clone();
            self.db_write(move |conn| -> Result<(), String> {
                crate::db::cicd::update_cicd_config(conn, &cfg).map_err(|e| e.to_string())?;
                Ok(())
            })??;
        }

        // Save modules: DELETE existing, INSERT new
        let config_id = config.id.clone();
        let modules_clone = modules.clone();
        // 模块行条件清理依赖配置级 buildTool / libSeparate，先快照避免 move 进闭包后无法借用
        let module_sanitize_ref = crate::db::cicd::sanitize_snapshot(&config);
        self.db_write(move |conn| -> Result<(), String> {
            conn.execute("DELETE FROM deploy_modules WHERE configId = ?1", rusqlite::params![&config_id])
                .map_err(|e| e.to_string())?;
            for (i, m) in modules_clone.iter().enumerate() {
                let mut module = crate::db::cicd::DeployModule {
                    id: format!("dm_{}", uuid::Uuid::new_v4().simple()),
                    config_id: config_id.clone(),
                    module_name: m.get("moduleName").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    module_path: m.get("modulePath").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    build_path: m.get("buildPath").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    build_command: m.get("buildCommand").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    build_tool: m.get("buildTool").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    output_path: m.get("outputPath").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    artifact_name: m.get("artifactName").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    artifact_type: m.get("artifactType").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    lib_filter_rules: m.get("libFilterRules").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    deploy_order: (i + 1) as i64,
                    deploy_path: m.get("deployPath").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    enabled: m.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                };
                // 模块行条件字段兜底清理（maven 模块隐藏构建目录/构建命令等）
                crate::db::cicd::sanitize_deploy_module_from_snapshot(&mut module, &module_sanitize_ref);
                crate::db::cicd::add_deploy_module(conn, &module).map_err(|e| e.to_string())?;
            }
            Ok(())
        })??;

        Ok(ApiResponse::ok(config))
    }

    // ============ Database Query ============

    /// Execute a SQL query on the given connection config and return results.
    /// Uses db_pool to establish a connection and db_ops to execute the query.
    pub async fn execute_db_query(
        &self,
        config: crate::db_pool::DbConnectionConfig,
        sql: &str,
    ) -> Result<serde_json::Value, String> {
        use crate::db_ops;

        // 统一走 connect_db（含 ES 路由），避免与 connect_db 的类型分支不一致
        let conn = connect_db(&config).await?;

        // Execute the query
        let result = db_ops::execute_query_direct(&conn, sql).await?;

        // Don't keep the connection (stateless for now)
        // In a real app we'd pool it

        Ok(result)
    }

    /// Test a database connection
    pub async fn test_db_connection(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
    ) -> Result<serde_json::Value, String> {
        crate::db_ops::test_connection(config).await
    }

    /// Get all databases for a connection
    pub async fn db_get_databases(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::get_databases(&conn).await
    }

    /// Get all tables for a database
    pub async fn db_get_tables(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_name: &str,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::get_tables(&conn, db_name).await
    }

    /// Get table structure
    pub async fn db_get_table_structure(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_name: Option<&str>,
        table: &str,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::get_table_structure(&conn, db_name, table).await
    }

    /// Get table data with pagination
    pub async fn db_get_table_data(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_name: Option<&str>,
        table: &str,
        limit: i64,
        offset: i64,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::get_table_data(&conn, db_name, table, limit, offset).await
    }

    // ── Redis Operations ──

    pub async fn db_redis_list_keys(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_index: i64,
        pattern: &str,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::redis_keys(&conn, db_index, pattern).await
    }

    pub async fn db_redis_get_value(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_index: i64,
        key: &str,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::redis_key_value(&conn, db_index, key).await
    }

    pub async fn db_redis_delete_key(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_index: i64,
        key: &str,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::redis_delete_key(&conn, db_index, key).await
    }

    /// Execute a raw Redis command string (e.g. "HGET key field", "LRANGE key 0 -1")
    /// after SELECTing the given db_index. Used by CLI for operations not covered
    /// by the dedicated helpers above.
    pub async fn db_redis_exec(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_index: i64,
        cmd_str: &str,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        match &conn {
            crate::db_pool::DbConnection::Redis(c) => {
                redis::cmd("SELECT")
                    .arg(db_index)
                    .query_async::<()>(&mut c.clone())
                    .await
                    .map_err(|e| format!("Redis SELECT failed: {}", e))?;
                crate::db_pool::execute_redis_command(c, cmd_str).await
            }
            _ => Err("Not a Redis connection".to_string()),
        }
    }

    /// Set a Redis string key with optional TTL (0 = no expiry).
    pub async fn db_redis_set_key(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_index: i64,
        key: &str,
        value: &str,
        ttl: i64,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::redis_set_key(&conn, db_index, key, value, ttl).await
    }

    /// Get Redis key metadata (type + ttl).
    pub async fn db_redis_key_info(
        &self,
        config: &crate::db_pool::DbConnectionConfig,
        db_index: i64,
        key: &str,
    ) -> Result<serde_json::Value, String> {
        let conn = connect_db(config).await?;
        crate::db_ops::redis_key_info(&conn, db_index, key).await
    }

    // ============ Log Stream (from log_stream module) ============

    pub fn logs_start_stream(
        &self,
        stream_id: String,
        server_ids: Vec<String>,
        command: String,
        tx: std::sync::mpsc::Sender<crate::logic::log_stream::LogStreamEvent>,
    ) -> Result<(), String> {
        crate::logic::log_stream::start_stream(self, &stream_id, &server_ids, &command, tx)
    }

    pub fn logs_stop_stream(&self, stream_id: &str) {
        crate::logic::log_stream::stop_stream(stream_id)
    }
}

/// 账号命令的 DB 访问入口（见 `crate::commands_account::AccountDb`）。
///
/// Tauri IPC 路径直接传 `&CoreService`：锁在 `db()` 里，`account_*` 命令自行
/// 加锁后调 `web_users::*` 纯逻辑。HTTP 路径不用本实现（见 webserver dispatch，
/// 它包 `Arc<Mutex<&Database>>` 以避免与 `state.core` 争同一把锁）。
impl crate::commands_account::AccountDb for CoreService {
    fn with_conn<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> T) -> Result<T, String> {
        self.db_read(f)
    }

    fn with_conn_mut<T>(&self, f: impl FnOnce(&rusqlite::Connection) -> T) -> Result<T, String> {
        self.db_write(f)
    }
}

async fn connect_db(config: &crate::db_pool::DbConnectionConfig) -> Result<crate::db_pool::DbConnection, String> {
    match crate::db_pool::normalize_db_type(&config.db_type).as_str() {
        "mysql" => crate::db_pool::connect_mysql(config).await,
        "postgres" => crate::db_pool::connect_postgres(config).await,
        "redis" => crate::db_pool::connect_redis(config).await,
        "sqlite" => crate::db_pool::connect_sqlite(config).await,
        "elasticsearch" => Ok(crate::db_pool::DbConnection::Elasticsearch(
            crate::es::EsClient::connect(config).await?,
        )),
        _ => Err(format!("Unsupported database type: {}", config.db_type)),
    }
}

#[cfg(test)]
mod cicd_save_tests {
    use super::*;

    fn temp_core(tag: &str) -> CoreService {
        let dir = std::env::temp_dir().join(format!(
            "st_cicd_save_{}_{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        CoreService::new(
            crate::db::Database::new(&dir.join("t.db")).unwrap(),
            dir,
        )
    }

    /// 回归：空 mavenProfile / parentBuildPath 是这两个字段的「未设置」形态，
    /// 曾被 empty_to_null 列表置成 null，导致 CLI/MCP 保存直接报反序列化失败
    #[test]
    fn saving_config_with_empty_profile_and_parent_path_works() {
        let core = temp_core("empty_profile");
        let resp = core
            .save_cicd_config_full(json!({
                "id": "cfg-a", "name": "商城后端", "deployBranch": "master",
                "mavenProfile": "", "parentBuildPath": "", "deployPath": "/opt/app",
                "restartScript": "sh run.sh", "buildTool": "maven", "buildMode": "single",
                "libSeparate": false, "requiresApproval": false, "parentBuildMode": false,
                "groupName": "默认", "healthCheckTimeout": 30, "healthCheckRetries": 3,
                "incrementalUpload": true, "createdAt": "", "updatedAt": "",
                "servers": [{ "serverId": "srv-1", "deployDir": "/opt/app" }],
            }))
            .expect("空 profile / 空构建目录不应导致保存失败");
        assert!(resp.success, "{:?}", resp.error);
        assert_eq!(resp.data.unwrap().maven_profile, "");
    }
}
