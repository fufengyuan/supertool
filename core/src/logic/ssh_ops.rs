use super::ssh;
use crate::db::servers;
use serde_json::{Value, json};

/// 把表单里的连接参数（host / port / username）覆盖到「按 id 从库解析出的配置」上。
///
/// 为什么需要：编辑既有服务器时前端不持有明文密码（密码框是空的），
/// 只能传 `serverId` 让后端取库里的凭据；但用户**可能同时改了 host/用户名**
/// （迁移机器、换账号）。若完全以库中值为准，"测试连接"测的就是旧地址；
/// 若以表单值为准，又会把空密码当凭据。这里按字段分开：
///   - host / port / username：表单非空则覆盖（用户输入优先）；
///   - password / ssh_key_path：**只来自库**，本函数绝不触碰。
fn apply_form_conn_overrides(
    cfg: &mut crate::logic::ssh::SshServerConfig,
    params: &Value,
) {
    if let Some(host) = params
        .get("host")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        cfg.host = host.to_string();
    }
    if let Some(port) = params
        .get("port")
        .and_then(|v| v.as_u64())
        .filter(|p| *p > 0 && *p <= u16::MAX as u64)
    {
        cfg.port = port as u32;
    }
    if let Some(username) = params
        .get("username")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        cfg.username = username.to_string();
    }
}


/// md5 内容校验的三种结果。
///
/// **不能用 `Result<bool>` 表达**：`Ok(false)`（远端没有 md5 工具）与
/// `Err`（内容确实不一致）一旦都被压成 `None`，损坏的文件就会带着「成功」
/// 的名义流到下游 —— 这正是本项目反复出现的「把失败伪装成没有数据」。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Md5Check {
    /// 远端 md5 与本地一致（内容确实写对了）
    Verified,
    /// 远端没有 md5/md5sum/openssl 之一，只做了长度校验
    NoTool,
    /// 无法判定（exec 失败 / 输出无法解析）。**不是**「校验通过」。
    Indeterminate(String),
}

impl Md5Check {
    /// 序列化给调用方的三态：`true`=已校验 / `false`=无工具 / `None`=未知。
    fn as_json_flag(&self) -> Option<bool> {
        match self {
            Md5Check::Verified => Some(true),
            Md5Check::NoTool => Some(false),
            Md5Check::Indeterminate(_) => None,
        }
    }
}

/// 只有传输层可恢复的错误才值得重试。
///
/// 「文件不存在」「权限拒绝」这类重试 N 次还是同样的错，只会让用户多等；
/// 而 socket 超时/连接重置/通道关闭恰恰是跨公网大文件上传的常态。
fn is_retryable_upload_error(err: &str) -> bool {
    const NEEDLES: [&str; 10] = [
        "Timed out",
        "timed out",
        "timeout",
        "连接",
        "socket",
        "Socket",
        "reset",
        "Reset",
        "broken",
        "closed",
    ];
    NEEDLES.iter().any(|n| err.contains(n))
}

/// shell 单引号转义（远端路径不可信）。
fn shell_quote_arg(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 本地文件 md5（小写 hex）。分块读取，避免大文件一次性进内存。
fn md5_file(path: &std::path::Path) -> Result<String, String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)
        .map_err(|e| format!("打开本地文件失败（计算 md5）: {}", e))?;
    let mut ctx = md5::Context::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("读取本地文件失败（计算 md5）: {}", e))?;
        if n == 0 {
            break;
        }
        ctx.consume(&buf[..n]);
    }
    Ok(format!("{:x}", ctx.compute()))
}

impl super::CoreService {
    pub async fn ssh_connect(&self, params: Value) -> Result<Value, String> {
        let server_id = params["id"].as_str().unwrap_or("").to_string();
        let param_pw = params
            .get("password")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        // 显式选了「密码」认证时忽略密钥路径（与保存时的互斥规则保持一致）
        let param_key = match params.get("authType").and_then(|v| v.as_str()) {
            Some("password") => None,
            _ => params
                .get("sshKeyPath")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
        };
        // 如果 params 没传密码也没传密钥，从 DB 查询凭据
        let (password, ssh_key_path) =
            if param_pw.is_none() && param_key.is_none() && !server_id.is_empty() {
                let sid = server_id.clone();
                let result: Result<(Option<String>, Option<String>), String> = self.with_db(|db| {
                    let resp = servers::get_server_by_id(db, sid);
                    match resp.data.flatten() {
                        Some(server) => Ok((server.password, server.ssh_key_path)),
                        None => Err("服务器不存在".to_string()),
                    }
                });
                let (pw, key) = result?;
                // 解密密码（DB 存的是加密后的）
                let decrypted_pw = pw.map(|p| crate::encryption::try_decrypt_password(&p));
                (decrypted_pw, key)
            } else {
                (param_pw, param_key)
            };
        let config = ssh::SshServerConfig {
            id: server_id,
            name: params["name"].as_str().unwrap_or("").to_string(),
            host: params["host"].as_str().unwrap_or("").to_string(),
            port: params["port"].as_u64().unwrap_or(22) as u32,
            username: params["username"].as_str().unwrap_or("").to_string(),
            password,
            ssh_key_path,
        };
        // 把阻塞的 TCP 连接 + SSH 握手移到 spawn_blocking 避免饿死 async 线程池
        let ssh_ref = self.ssh.clone();
        let config_clone = config.clone();
        tokio::task::spawn_blocking(move || ssh_ref.connect(&config_clone))
            .await
            .map_err(|e| format!("SSH 连接任务失败: {}", e))??;
        Ok(json!({"success": true}))
    }
    pub async fn ssh_disconnect(&self, server_id: &str) -> Result<Value, String> {
        self.ssh.disconnect(server_id);
        Ok(json!({"success": true}))
    }
    pub async fn ssh_is_connected(&self, server_id: &str) -> Result<Value, String> {
        Ok(json!({"connected": self.ssh.is_connected(server_id)}))
    }
    /// 确保 SSH 已连接（如未连接则自动重连），供 SFTP 命令使用
    pub async fn ensure_ssh_connected(&self, server_id: &str) -> Result<(), String> {
        if self.ssh.is_connected(server_id) {
            return Ok(());
        }
        // 从 DB 获取服务器信息并重连
        let server = self.get_server_by_id(server_id).await?;
        let data = server.as_object().ok_or_else(|| format!("未找到服务器: {}（可用 stool server list 核对 id）", server_id))?;
        let config = json!({
            "id": data.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            "name": data.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            "host": data.get("host").and_then(|v| v.as_str()).unwrap_or(""),
            "port": data.get("port").and_then(|v| v.as_u64()).unwrap_or(22),
            "username": data.get("username").and_then(|v| v.as_str()).unwrap_or(""),
            "password": data.get("password").and_then(|v| v.as_str()),
            "sshKeyPath": data.get("sshKeyPath").and_then(|v| v.as_str()),
        });
        self.ssh_connect(config).await?;
        Ok(())
    }
    /// 测试 SSH 连通性。
    ///
    /// # 凭据来源（两种）
    ///
    /// 1. **只给 `serverId`（推荐）**：后端按 id 从库里取凭据。
    ///    **明文密码完全不经过前端** —— 前端只需传一个 id，
    ///    生产服务器的 root 密码不会出现在浏览器内存里。
    /// 2. 显式字段（`host`/`username`/`password`/`sshKeyPath`）：用于
    ///    **尚未保存**的表单（新建服务器时"测试连接"按钮要能用），
    ///    此时凭据是用户刚输入的，本来就在前端内存里，不构成额外暴露。
    ///
    /// # 修复的两个 bug（2026-10-03）
    ///
    /// - **参数名不匹配**：原来只读 `params["id"]`，而 Web 层传的是 `serverId`，
    ///   导致"只传 id 让后端取凭据"这条路径**从未生效**，前端只能传明文密码。
    /// - **取到的是密文**：从库里读出的 `server.password` 是**加密后的密文**，
    ///   原来直接当密码去认证 —— 必然失败（且失败信息会误导为"密码错误"）。
    ///   现在经 `decrypt_password_strict` 解密，失败则明确报错。
    pub async fn ssh_test_connection(&self, params: Value) -> Result<Value, String> {
        // 兼容两种命名：Web/前端用 serverId，部分内部调用用 id
        let server_id = params
            .get("serverId")
            .or_else(|| params.get("server_id"))
            .or_else(|| params.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let param_pw = params
            .get("password")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        // 显式选了「密码」认证时忽略密钥路径（与保存时的互斥规则保持一致）
        let param_key = match params.get("authType").and_then(|v| v.as_str()) {
            Some("password") => None,
            _ => params
                .get("sshKeyPath")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
        };

        // 有 serverId 且前端未提供凭据 → 后端自行取（**这是推荐路径**）
        let use_db_credentials = !server_id.is_empty() && param_pw.is_none() && param_key.is_none();

        if use_db_credentials {
            // 复用统一的凭据解析入口（含解密 + 空值过滤 + 缺凭据报错），
            // 不在两处各写一套 —— 那种重复正是上面两个 bug 的温床。
            let mut cfg = self.resolve_ssh_config(&server_id)?;
            // 前端表单可能改了连接参数（如迁移机器/换用户），而非空即生效；
            // **凭据（password / ssh_key_path）永远来自库**，绝不从表单补齐。
            apply_form_conn_overrides(&mut cfg, &params);
            self.ssh.test_connection(&cfg)?;
            return Ok(json!({"success": true}));
        }

        let config = ssh::SshServerConfig {
            id: server_id,
            name: params["name"].as_str().unwrap_or("").to_string(),
            host: params["host"].as_str().unwrap_or("").to_string(),
            port: params["port"].as_u64().unwrap_or(22) as u32,
            username: params["username"].as_str().unwrap_or("").to_string(),
            password: param_pw,
            ssh_key_path: param_key,
        };
        self.ssh.test_connection(&config)?;
        Ok(json!({"success": true}))
    }
    pub async fn exec_ssh_command(&self, server_id: &str, command: &str) -> Result<Value, String> {
        let sid = server_id.to_string();
        let cmd = command.to_string();
        let result = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid, &cmd))
            .await?;
        Ok(json!(result))
    }
    /// 使用独立 SSH 连接批量执行命令（不共享连接池，不影响终端）
    pub async fn exec_ssh_commands_independent(
        &self,
        params: Value,
        commands: Vec<String>,
    ) -> Result<Value, String> {
        // ★ 安全护栏（三端共用的唯一实现，见 logic/ssh_guard.rs 的模块注释）。
        //   该函数的调用方是「服务器监控」（Tauri 与 Web），commands 来自**调用方**；
        //   Web 是远程可登录面，GUI 的"人工确认"前提不成立 —— 实测 Web 上
        //   `rm -rf …` 不会被拦。在此（多路径汇聚点）拦一次，两个调用方都受保护。
        //   整批拒绝而非跳过：部分结果会让监控页把缺项显示成空值。
        crate::logic::ssh_guard::ensure_commands_safe(&commands)?;
        let config = ssh::SshServerConfig {
            id: params["id"].as_str().unwrap_or("").to_string(),
            name: params["name"].as_str().unwrap_or("").to_string(),
            host: params["host"].as_str().unwrap_or("").to_string(),
            port: params["port"].as_u64().unwrap_or(22) as u32,
            username: params["username"].as_str().unwrap_or("").to_string(),
            password: params
                .get("password")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
            ssh_key_path: params
                .get("sshKeyPath")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
        };
        let ssh = self.ssh.clone();
        let results =
            tokio::task::spawn_blocking(move || ssh.exec_commands_independent(&config, &commands))
                .await
                .map_err(|e| format!("SSH 批量命令执行失败: {}\n", e))??;
        let mut json_results = serde_json::Map::new();
        for (cmd, result) in results {
            json_results.insert(
                cmd,
                json!({
                    "output": result.output,
                    "success": result.success,
                    "exitCode": result.exit_code,
                    // 输出被截断时必须回传：调用方不能把不完整输出当完整结果用
                    "truncated": result.truncated,
                }),
            );
        }
        Ok(json!({ "success": true, "results": json_results }))
    }
    /// 使用独立 SSH 连接按服务器 id 批量执行只读/监控等命令（凭据由 core 从库中解析，不经过 UI）。
    /// 与 `exec_ssh_commands_independent` 共用同一安全护栏（高危命令整批拒绝）。
    pub async fn exec_ssh_commands_for_server(
        &self,
        server_id: &str,
        commands: Vec<String>,
    ) -> Result<Value, String> {
        crate::logic::ssh_guard::ensure_commands_safe(&commands)?;
        let config = self.resolve_ssh_config(server_id)?;
        let ssh = self.ssh.clone();
        let results = tokio::task::spawn_blocking(move || {
            ssh.exec_commands_independent(&config, &commands)
        })
        .await
        .map_err(|e| format!("SSH 批量命令执行失败: {}", e))??;
        let mut json_results = serde_json::Map::new();
        for (cmd, result) in results {
            json_results.insert(
                cmd,
                json!({
                    "output": result.output,
                    "errorOutput": result.error_output,
                    "success": result.success,
                    "exitCode": result.exit_code,
                    "truncated": result.truncated,
                }),
            );
        }
        Ok(json!({ "success": true, "results": json_results }))
    }

    /// 在一条可复用的命名 SSH 连接（连接池 alias）上执行命令：
    /// 未连接时按 server_id 从库解析凭据连接；执行失败自动清理并重连一次。
    /// 供 Lite 主机监视轮询等场景复用，避免每次采样都重新握手；凭据不离开 core。
    pub async fn exec_ssh_command_with_alias(
        &self,
        alias: &str,
        server_id: &str,
        command: &str,
    ) -> Result<Value, String> {
        crate::logic::ssh_guard::ensure_commands_safe(&[command.to_string()])?;
        let mut config = self.resolve_ssh_config(server_id)?;
        config.id = alias.to_string();
        let ssh = self.ssh.clone();
        let alias_s = alias.to_string();
        let cmd_s = command.to_string();
        let res = tokio::task::spawn_blocking(move || -> Result<crate::logic::ssh::ExecResult, String> {
            if !ssh.is_connected(&alias_s) {
                ssh.connect(&config)?;
            }
            match ssh.exec_command(&alias_s, &cmd_s) {
                Ok(r) => Ok(r),
                Err(first) => {
                    ssh.disconnect(&alias_s);
                    ssh.connect(&config)
                        .map_err(|e| format!("{}（重连失败：{}）", first, e))?;
                    ssh.exec_command(&alias_s, &cmd_s)
                }
            }
        })
        .await
        .map_err(|e| format!("SSH 命令执行失败: {}", e))??;
        Ok(json!({
            "output": res.output,
            "errorOutput": res.error_output,
            "success": res.success,
            "exitCode": res.exit_code,
            "truncated": res.truncated,
        }))
    }
    pub async fn sftp_list_dir(&self, server_id: &str, remote_path: &str) -> Result<Value, String> {
        let sid = server_id.to_string();
        let rp = remote_path.to_string();
        // 同时解析真实路径（如 "~" → /home/user），供 UI 面包屑与后续拼接路径使用。
        let (resolved, files) = self
            .run_ssh_with_retry(server_id, move |ssh| {
                let resolved = ssh.resolve_remote_path(&sid, &rp)?;
                let files = ssh.list_remote_dir(&sid, &rp)?;
                Ok((resolved, files))
            })
            .await?;
        Ok(json!({"success": true, "path": resolved, "files": files}))
    }
    pub async fn sftp_download_file(
        &self,
        server_id: &str,
        remote_path: &str,
    ) -> Result<Value, String> {
        let sid = server_id.to_string();
        let rp = remote_path.to_string();
        let content = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.download_file_base64(&sid, &rp))
            .await?;
        Ok(json!({"success": true, "content": content}))
    }
    /// SFTP: 覆盖写入远程文本文件（文件编辑器保存）
    pub async fn sftp_write_text_file(
        &self,
        server_id: &str,
        remote_path: &str,
        content: &str,
    ) -> Result<Value, String> {
        let path = validate_remote_path(remote_path)?.to_string();
        let sid = server_id.to_string();
        let body = content.to_string();
        let written = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.write_remote_text_file(&sid, &path, &body)
            })
            .await?;
        Ok(json!({"success": true, "data": {"bytesWritten": written}}))
    }

    /// SFTP: 远程解压压缩包（双击压缩包时调用）
    ///
    /// 解压到压缩包所在目录。路径来自调用方，所以先过 validate_remote_path
    /// （绝对路径 / 无 .. / 非根），再对目录与文件名分别做单引号转义 ——
    /// 文件名里带空格或引号在真实服务器上很常见。
    pub async fn sftp_extract_archive(
        &self,
        server_id: &str,
        remote_path: &str,
    ) -> Result<Value, String> {
        let path = validate_remote_path(remote_path)?;
        let (dir, name) = match path.rsplit_once('/') {
            Some((d, n)) if !n.is_empty() => (if d.is_empty() { "/" } else { d }, n),
            _ => return Err(format!("无法解析文件路径: {}", path)),
        };
        let kind = archive_kind(name).ok_or_else(|| {
            format!(
                "不支持自动解压: {}（支持 zip/jar/war/tar/tar.gz/tgz/tar.bz2/tar.xz）",
                name
            )
        })?;
        let cmd = build_extract_command(dir, name, kind);
        let resp = self.exec_ssh_command(server_id, &cmd).await?;
        let ok = resp
            .get("success")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let output = resp
            .get("output")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let err_output = resp
            .get("error_output")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !ok {
            let detail = if !err_output.trim().is_empty() {
                err_output.trim().to_string()
            } else if !output.trim().is_empty() {
                output.trim().to_string()
            } else {
                "未知错误（目标机可能缺少 unzip / tar）".to_string()
            };
            return Err(format!("解压失败: {}", detail));
        }
        Ok(json!({
            "success": true,
            "data": { "targetDir": dir, "file": name, "kind": kind, "output": output },
        }))
    }

    pub async fn sftp_rename(
        &self,
        server_id: &str,
        from: &str,
        to: &str,
    ) -> Result<Value, String> {
        let from = crate::logic::nginx::validate_delete_path(from)?;
        let to = crate::logic::nginx::validate_delete_path(to)?;
        if from == to {
            return Err("源路径与目标路径相同".to_string());
        }
        let sid = server_id.to_string();
        self.run_ssh_with_retry(server_id, move |ssh| {
            ssh.rename_remote_path(&sid, &from, &to)
        })
        .await?;
        Ok(json!({"success": true}))
    }

    pub async fn sftp_delete_path(
        &self,
        server_id: &str,
        remote_path: &str,
        is_dir: bool,
    ) -> Result<Value, String> {
        let rp = crate::logic::nginx::validate_delete_path(remote_path)?;
        let sid = server_id.to_string();
        self.run_ssh_with_retry(server_id, move |ssh| {
            ssh.delete_remote_path(&sid, &rp, is_dir)
        })
        .await?;
        Ok(json!({"success": true}))
    }

    pub async fn sftp_create_dir(
        &self,
        server_id: &str,
        remote_path: &str,
    ) -> Result<Value, String> {
        let sid = server_id.to_string();
        let rp = remote_path.to_string();
        self.run_ssh_with_retry(server_id, move |ssh| ssh.create_remote_dir(&sid, &rp))
            .await?;
        Ok(json!({"success": true}))
    }
    pub async fn sftp_delete_file(
        &self,
        server_id: &str,
        remote_path: &str,
    ) -> Result<Value, String> {
        // 服务端路径护栏（CLAUDE.md 第 15 条）。
        //
        // 放在 core 这个**汇聚点**而非各调用方：本函数有 3 个调用方
        // （tauri 的 is_dir=false 分支、web dispatch、CLI），原先只有
        // tauri 的 is_dir=true 分支做了校验 —— 正是本仓库反复出现的
        // 「同一事实两处定义、一处漏了」。在这里校验一次，三条路径同时受益，
        // 也防止将来新增调用方再次漏掉。
        //
        // 复用 nginx::validate_delete_path（非空/绝对路径/非根/层级≥2/无 `..`），
        // 不另写一套规则。
        let rp = crate::logic::nginx::validate_delete_path(remote_path)?;
        let sid = server_id.to_string();
        self.run_ssh_with_retry(server_id, move |ssh| ssh.delete_remote_file(&sid, &rp))
            .await?;
        Ok(json!({"success": true}))
    }
    /// SFTP: 递归统计远端目录项目数（不跟随符号链接，删除确认卡片用）
    pub async fn sftp_count_tree(
        &self,
        server_id: &str,
        remote_path: &str,
    ) -> Result<Value, String> {
        let rp = validate_remote_path(remote_path)?.to_string();
        let sid = server_id.to_string();
        let count = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.count_remote_tree(&sid, &rp))
            .await?;
        Ok(json!({"success": true, "count": count}))
    }

    /// SFTP: 递归下载远端文件夹到本地目录（跳过符号链接）
    pub async fn sftp_download_dir(
        &self,
        server_id: &str,
        remote_path: &str,
        local_path: &str,
    ) -> Result<Value, String> {
        let rp = validate_remote_path(remote_path)?.to_string();
        let lp = local_path.to_string();
        let sid = server_id.to_string();
        let (bytes, files) = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.download_dir_recursive(&sid, &rp, &lp)
            })
            .await?;
        Ok(json!({"success": true, "data": {"bytesDownloaded": bytes, "filesDownloaded": files}}))
    }

    /// SFTP: 下载到本地路径
    pub async fn sftp_download_to_local(
        &self,
        server_id: &str,
        remote_path: &str,
        local_path: &str,
    ) -> Result<Value, String> {
        let sid = server_id.to_string();
        let rp = remote_path.to_string();
        let lp = local_path.to_string();
        let size = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.download_file(&sid, &rp, &lp))
            .await?;
        Ok(json!({"success": true, "data": {"bytesDownloaded": size, "localPath": local_path}}))
    }

    /// SFTP: 下载到本地路径，带进度回调（通过 progress_cb 上报已下载/总字节数）
    /// 用于离线日志查看的下载进度展示
    pub async fn sftp_download_to_local_with_progress(
        &self,
        server_id: &str,
        remote_path: &str,
        local_path: &str,
        progress_cb: std::sync::Arc<dyn Fn(u64, u64) + Send + Sync>,
    ) -> Result<Value, String> {
        let sid = server_id.to_string();
        let rp = remote_path.to_string();
        let lp = local_path.to_string();
        let ssh = self.clone_ssh();
        let result = tokio::task::spawn_blocking(move || {
            ssh.download_file_with_progress(&sid, &rp, &lp, Some(&|d, t| progress_cb(d, t)))
        })
        .await
        .map_err(|e| format!("SSH 操作失败: {}", e))?;
        let size = result?;
        Ok(json!({"success": true, "data": {"bytesDownloaded": size, "localPath": local_path}}))
    }
    /// SFTP: 上传文件到远程
    ///
    /// ## 编排层职责（2026-12-16 补）
    ///
    /// 1. **多次续传重试**：`run_ssh_with_retry` 只重试一次，而跨公网大文件可能
    ///    反复卡顿。这里对文件上传做「最多 N 次、每次从 .part 续传」的循环，
    ///    所以每次重试都是**接着传**而不是从 0 重来。
    /// 2. **内容校验**：SFTP 只保证字节写进去了，不保证写对。上传后用远端
    ///    md5sum 与本地 md5 对比，不一致直接报错 —— 不让损坏的文件带着
    ///    「成功」的名义流到下游构建。
    pub async fn sftp_upload_to_remote(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
    ) -> Result<Value, String> {
        let metadata = tokio::fs::metadata(local_path)
            .await
            .map_err(|e| format!("读取本地文件失败: {}", e))?;
        if metadata.is_dir() {
            // 目录 → 递归上传
            let sid = server_id.to_string();
            let lp = local_path.to_string();
            let rp = remote_path.to_string();
            let size = self
                .run_ssh_with_retry(server_id, move |ssh| {
                    ssh.upload_dir_recursive(&sid, &lp, &rp)
                })
                .await?;
            Ok(json!({"success": true, "data": {"bytesUploaded": size, "remotePath": remote_path}}))
        } else {
            // 文件 → 单文件上传（带续传重试）
            let size = self
                .upload_file_with_resume(server_id, local_path, remote_path, None)
                .await?;
            // 内容校验：长度已由 core 校验，这里再比对 md5。
            // 三态必须如实回传：None（无法判定）绝不能被当成通过。
            let verified = self
                .verify_remote_md5(server_id, local_path, remote_path)
                .await?;
            if let Md5Check::Indeterminate(why) = &verified {
                log::warn!("[SFTP] md5 check inconclusive for {}: {}", remote_path, why);
            }
            Ok(json!({"success": true, "data": {
                "bytesUploaded": size,
                "remotePath": remote_path,
                "md5Verified": verified.as_json_flag(),
            }}))
        }
    }

    /// 单文件上传 + 续传重试（内部使用）。
    ///
    /// 重试的价值来自 core 的断点续传：每次失败后 `.part` 保留已传字节，
    /// 下一次尝试从那里继续。没有续传时重试 = 从 0 重来，30MB 跨公网几乎
    /// 不可能一次性成功（这正是用户「上传持续超时」的体验）。
    async fn upload_file_with_resume(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
        progress_cb: Option<std::sync::Arc<dyn Fn(u64, u64) + Send + Sync>>,
    ) -> Result<u64, String> {
        const MAX_ATTEMPTS: u32 = 4;
        let mut last_err = String::new();
        for attempt in 1..=MAX_ATTEMPTS {
            let sid = server_id.to_string();
            let lp = local_path.to_string();
            let rp = remote_path.to_string();
            let cb = progress_cb.clone();
            let ssh = self.clone_ssh();
            let result = tokio::task::spawn_blocking(move || match cb {
                Some(cb) => ssh.upload_file_with_progress(&sid, &lp, &rp, Some(&|d, t| cb(d, t))),
                None => ssh.upload_file(&sid, &lp, &rp),
            })
            .await
            .map_err(|e| format!("SSH 操作失败: {}", e))?;
            match result {
                Ok(n) => return Ok(n),
                Err(e) => {
                    last_err = e.clone();
                    // 只有「传输层可恢复」的错误才重试；文件不存在/权限这类重试无意义
                    if !is_retryable_upload_error(&e) || attempt == MAX_ATTEMPTS {
                        return Err(e);
                    }
                    log::warn!(
                        "[SFTP] upload attempt {}/{} failed for {}, will resume: {}",
                        attempt, MAX_ATTEMPTS, remote_path, e
                    );
                    // 连接可能已死，重连后再续传（续传依靠远端 .part，不依赖旧连接）
                    self.ssh.disconnect(server_id);
                    if let Err(re) = self.ensure_ssh_connected(server_id).await {
                        last_err = format!("{}（重连失败: {}）", last_err, re);
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(
                        500 * attempt as u64,
                    ))
                    .await;
                }
            }
        }
        Err(last_err)
    }

    /// 上传后用 md5 校验远端内容。
    ///
    /// 三态返回，**绝不把「无法判定」当成通过**：
    /// - `Verified`：远端 md5 与本地一致；
    /// - `NoTool`：远端没有 md5/md5sum/openssl，只做了长度校验（由 core 的 stat 完成）；
    /// - `Indeterminate`：exec 失败或输出解析不出 md5 —— 内容未知。
    ///
    /// 内容确实不一致时返回 `Err`。
    async fn verify_remote_md5(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
    ) -> Result<Md5Check, String> {
        let local_md5 = md5_file(std::path::Path::new(local_path))?;
        let quoted = shell_quote_arg(remote_path);
        // md5sum（GNU）/ md5（BSD/macOS 远端）/ openssl 三种，取第一个可用的
        let cmd = format!(
            "if command -v md5sum >/dev/null 2>&1; then md5sum {} | cut -d' ' -f1; \
             elif command -v md5 >/dev/null 2>&1; then md5 -q {}; \
             elif command -v openssl >/dev/null 2>&1; then openssl md5 {} | sed 's/.*= //'; \
             else echo NO_MD5_TOOL; fi",
            quoted, quoted, quoted
        );
        let out = match self.exec_ssh_command(server_id, &cmd).await {
            Ok(v) => v,
            Err(e) => return Ok(Md5Check::Indeterminate(format!("执行校验命令失败: {}", e))),
        };
        let text = out.get("output").and_then(|v| v.as_str()).unwrap_or("");
        if text.contains("NO_MD5_TOOL") {
            log::warn!("[SFTP] remote has no md5 tool, only length checked: {}", remote_path);
            return Ok(Md5Check::NoTool);
        }
        let parsed = text
            .lines()
            .map(|l| l.trim())
            .find(|l| l.len() == 32 && l.chars().all(|c| c.is_ascii_hexdigit()));
        let Some(remote_md5) = parsed else {
            // 输出里没有 32 位 hex：可能是 md5 工具存在但报错（权限/文件消失）。
            // 这是「校验没做成」，不是「校验通过」。
            return Ok(Md5Check::Indeterminate(format!("无法解析远端 md5 输出: {}", text.trim())));
        };
        if !remote_md5.eq_ignore_ascii_case(&local_md5) {
            return Err(format!(
                "上传内容校验失败：本地 md5={} / 远端 md5={}（{}）。文件已损坏，请重传",
                local_md5, remote_md5, remote_path
            ));
        }
        Ok(Md5Check::Verified)
    }
    /// SFTP: 上传文件到远程，带进度回调（通过 progress_cb 上报已上传/总字节数）
    ///
    /// 与 `sftp_upload_to_remote` 共用同一套续传重试与 md5 校验 —— 两条路径
    /// 若各写一份，必然出现「GUI 能续传、CLI 不能」的分叉（本项目反复踩过）。
    pub async fn sftp_upload_to_remote_with_progress(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
        progress_cb: std::sync::Arc<dyn Fn(u64, u64) + Send + Sync>,
    ) -> Result<Value, String> {
        let size = self
            .upload_file_with_resume(server_id, local_path, remote_path, Some(progress_cb))
            .await?;
        let verified = self
            .verify_remote_md5(server_id, local_path, remote_path)
            .await?;
        if let Md5Check::Indeterminate(why) = &verified {
            log::warn!("[SFTP] md5 check inconclusive for {}: {}", remote_path, why);
        }
        Ok(json!({"success": true, "data": {
            "bytesUploaded": size,
            "remotePath": remote_path,
            "md5Verified": verified.as_json_flag(),
        }}))
    }
    /// SFTP: 递归上传目录
    pub async fn sftp_upload_dir_recursive(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
    ) -> Result<Value, String> {
        let sid = server_id.to_string();
        let lp = local_path.to_string();
        let rp = remote_path.to_string();
        let size = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.upload_dir_recursive(&sid, &lp, &rp)
            })
            .await?;
        Ok(json!({"success": true, "data": {"bytesUploaded": size, "remotePath": remote_path}}))
    }

    /// 目录 zip 打包上传 + 远程解压（参考 CICD 部署：单文件传输，快且保留结构）。
    /// 本地用系统 zip 打包 → sftp 上传 → ssh 远程 unzip -o 解压到目标目录。
    pub async fn sftp_upload_dir_as_zip(
        &self,
        server_id: &str,
        local_dir: &str,
        remote_dir: &str,
    ) -> Result<Value, String> {
        if !std::path::Path::new(local_dir).is_dir() {
            return Err("本地路径不是目录".to_string());
        }
        let q = |s: &str| s.replace('\'', "'\\''");

        // 1. 本地打包（系统 zip，macOS/Linux 自带）
        let ts = chrono::Utc::now().timestamp_millis();
        let zip_path = format!("/tmp/supertool-sftp-{}.zip", ts);
        let out = std::process::Command::new("zip")
            .args(["-r", &zip_path, "."])
            .current_dir(local_dir)
            .output()
            .map_err(|e| format!("zip 命令启动失败: {}", e))?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&zip_path);
            return Err(format!(
                "本地打包失败: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }

        // 2. 确保远程目录存在并上传 zip
        let rdir = remote_dir.trim_end_matches('/').to_string();
        {
            let sid = server_id.to_string();
            let mkdir_cmd = format!("mkdir -p '{}'", q(&rdir));
            let _ = self
                .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid, &mkdir_cmd))
                .await?;
        }
        let remote_zip = format!("{}/.supertool-upload.zip", rdir);
        self.sftp_upload_to_remote(server_id, &zip_path, &remote_zip)
            .await?;

        // 3. 远程解压并清理
        {
            let sid = server_id.to_string();
            let unzip_cmd = format!(
                "cd '{}' && unzip -o .supertool-upload.zip && rm -f .supertool-upload.zip",
                q(&rdir)
            );
            let res = self
                .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid, &unzip_cmd))
                .await?;
            if !res.success {
                let _ = std::fs::remove_file(&zip_path);
                return Err(format!("远程解压失败: {}", res.error_output));
            }
        }

        // 4. 清理本地 zip
        let _ = std::fs::remove_file(&zip_path);

        Ok(json!({"success": true, "data": {"remotePath": rdir}}))
    }
    // ============ PTY Terminal 包装方法 ============
    pub async fn ssh_create_terminal(
        &self,
        server_id: &str,
        terminal_id: &str,
        rows: u32,
        cols: u32,
    ) -> Result<Value, String> {
        let sid = server_id.to_string();
        let tid = terminal_id.to_string();
        self.run_ssh_blocking(move |ssh| ssh.create_terminal(&sid, &tid, rows, cols))
            .await?;
        Ok(json!({"success": true, "terminalId": terminal_id}))
    }
    pub async fn ssh_read_terminal(&self, terminal_id: &str) -> Result<Value, String> {
        let tid = terminal_id.to_string();
        let data = self
            .run_ssh_blocking(move |ssh| ssh.read_terminal(&tid))
            .await?;
        Ok(json!({"success": true, "data": data}))
    }
    pub async fn ssh_write_to_terminal(
        &self,
        terminal_id: &str,
        data: &str,
    ) -> Result<Value, String> {
        let tid = terminal_id.to_string();
        let d = data.to_string();
        self.run_ssh_blocking(move |ssh| ssh.write_to_terminal(&tid, &d))
            .await?;
        Ok(json!({"success": true}))
    }
    pub async fn ssh_resize_terminal(
        &self,
        terminal_id: &str,
        rows: u32,
        cols: u32,
    ) -> Result<Value, String> {
        let tid = terminal_id.to_string();
        self.run_ssh_blocking(move |ssh| ssh.resize_terminal(&tid, rows, cols))
            .await?;
        Ok(json!({"success": true}))
    }
    pub async fn ssh_close_terminal(&self, terminal_id: &str) -> Result<Value, String> {
        let tid = terminal_id.to_string();
        self.run_ssh_blocking(move |ssh| ssh.close_terminal(&tid))
            .await?;
        Ok(json!({"success": true}))
    }
    pub async fn ssh_is_terminal_active(&self, terminal_id: &str) -> bool {
        self.ssh.is_terminal_active(terminal_id)
    }
    // ============ Git 操作包装方法 ============
}

#[cfg(test)]
mod sftp_delete_guard_tests {
    use super::*;

    /// `sftp_delete_file` 必须在**建立 SSH 连接之前**就拒绝危险路径。
    ///
    /// 回归背景（2026-10-14）：同名的 tauri 命令有 `validate_delete_path`，
    /// 而 core 的 `sftp_delete_file` **没有** —— 它的三个调用方
    /// （tauri 的 is_dir=false 分支、web dispatch、CLI）因此都绕过了护栏。
    /// web 层是面向远程请求的入口：传 `filePath="/"` + `isDir=true`
    /// 即可拼出 `rm -rf '/'` 在目标服务器执行。
    ///
    /// 遵循 CLAUDE.md 第 18 条：断言**拒绝理由出自护栏**（含「拒绝」），
    /// 而非仅断言"失败"——否则可能因环境/网络碰巧失败而假通过。
    #[tokio::test]
    async fn dangerous_paths_rejected_before_any_ssh_connection() {
        let dir = std::env::temp_dir().join(format!("sftp_guard_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = crate::db::Database::new(&dir.join("t.db")).unwrap();
        let svc = crate::logic::CoreService::new(db, dir.clone());

        // 用**不存在的 server_id**：若护栏未生效，错误会是「服务器不存在/SSH 失败」；
        // 护栏生效则错误必然来自路径校验（含「拒绝」）。
        for path in ["/", "//", "/etc", "/usr", "/etc/../etc", "relative", "", "   "] {
            let err = svc
                .sftp_delete_file("no-such-server", path)
                .await
                .expect_err(&format!("{:?} 应被拒绝", path)[..]);
            assert!(
                err.contains("拒绝"),
                "路径 {:?} 的拒绝理由应出自护栏，实际为 {:?}。\
                 若这里是 SSH/服务器相关错误，说明护栏没生效（测试会假通过）。",
                path,
                err
            );
        }
    }

    /// 合法路径不得被护栏拒绝（避免一刀切把功能废掉）。
    /// 这里预期它会因「服务器不存在」而失败 —— 关键是不能是「拒绝删除」。
    #[tokio::test]
    async fn legitimate_paths_pass_the_guard() {
        let dir = std::env::temp_dir().join(format!("sftp_ok_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = crate::db::Database::new(&dir.join("t.db")).unwrap();
        let svc = crate::logic::CoreService::new(db, dir.clone());

        let err = svc
            .sftp_delete_file("no-such-server", "/tmp/some/file.log")
            .await
            .expect_err("无此服务器，应失败");
        assert!(
            !err.contains("拒绝"),
            "合法路径不应被护栏拦下，实际: {:?}",
            err
        );
    }
}


// ─────────────── SFTP 解压/路径校验（纯函数，便于单测） ───────────────

/// 单引号转义（远程 shell 用）。本文件内自用，避免跨模块依赖。
fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 校验远程文件路径：绝对路径、非根、不含 ..、非空。
///
/// 刻意不要求层级 >= 2：解压/写文件只作用于该文件本身，/tmp/x.zip 是正常输入，
/// 而删除类操作那条规则（nginx::validate_delete_path）要求更深，两者目的不同。
fn validate_remote_path(path: &str) -> Result<&str, String> {
    let t = path.trim();
    if t.is_empty() {
        return Err("远程路径不能为空".to_string());
    }
    if !t.starts_with('/') {
        return Err(format!("必须是绝对路径: {}", t));
    }
    if t == "/" {
        return Err("不能对根目录执行该操作".to_string());
    }
    if t.split('/').any(|seg| seg == "..") {
        return Err(format!("路径不能包含 ..: {}", t));
    }
    Ok(t)
}

/// 归档扩展名 → 解压方式。None = 不支持自动解压。
fn archive_kind(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    // ★ 顺序敏感：多段后缀必须排在单段之前，否则 a.tar.gz 会先命中 .gz。
    // 单文件压缩（.gz/.bz2/.xz/.zst）也要支持：日志轮转出来的
    // xxx.log.2026-11-01.0.gz 就是单文件 gzip，用户双击的期望就是解压出明文。
    for (suffix, kind) in [
        (".tar.gz", "tgz"),
        (".tgz", "tgz"),
        (".tar.bz2", "tbz2"),
        (".tbz2", "tbz2"),
        (".tar.xz", "txz"),
        (".txz", "txz"),
        (".tar", "tar"),
        (".zip", "zip"),
        (".jar", "zip"),
        (".war", "zip"),
        (".gz", "gzip"),
        (".bz2", "bzip2"),
        (".xz", "xz"),
        (".zst", "zstd"),
    ] {
        if lower.ends_with(suffix) {
            return Some(kind);
        }
    }
    None
}

/// 拼解压命令：先 cd 到文件所在目录，再按类型解压（覆盖同名文件）。
fn build_extract_command(dir: &str, file_name: &str, kind: &str) -> String {
    let d = sq(dir);
    let f = sq(file_name);
    match kind {
        "zip" => format!("cd {} && unzip -o -q {} 2>&1", d, f),
        "tgz" => format!("cd {} && tar -xzf {} 2>&1", d, f),
        "tbz2" => format!("cd {} && tar -xjf {} 2>&1", d, f),
        "txz" => format!("cd {} && tar -xJf {} 2>&1", d, f),
        // 单文件压缩：-k 保留原压缩包（否则解压完包就没了，用户会以为文件丢失）
        "gzip" => format!("cd {} && gzip -dk -- {} 2>&1", d, f),
        "bzip2" => format!("cd {} && bzip2 -dk -- {} 2>&1", d, f),
        "xz" => format!("cd {} && xz -dk -- {} 2>&1", d, f),
        "zstd" => format!("cd {} && zstd -d --keep -- {} 2>&1", d, f),
        _ => format!("cd {} && tar -xf {} 2>&1", d, f),
    }
}

#[cfg(test)]
mod sftp_archive_tests {
    use super::*;

    #[test]
    fn archive_kind_covers_common_suffixes_case_insensitively() {
        assert_eq!(archive_kind("app.zip"), Some("zip"));
        assert_eq!(archive_kind("APP.ZIP"), Some("zip"));
        assert_eq!(archive_kind("a.tar.gz"), Some("tgz"));
        assert_eq!(archive_kind("a.tgz"), Some("tgz"));
        assert_eq!(archive_kind("a.tar.bz2"), Some("tbz2"));
        assert_eq!(archive_kind("a.tar.xz"), Some("txz"));
        assert_eq!(archive_kind("a.tar"), Some("tar"));
        // jar/war 本质是 zip，双击解压对运维很实用
        assert_eq!(archive_kind("server.jar"), Some("zip"));
        // 不能把 .tar.gz 误判成 .tar/.gz（后缀顺序敏感）
        assert_eq!(archive_kind("x.tar.gz"), Some("tgz"));
        // 单文件压缩必须识别 —— 日志轮转产物 xxx.log.2026-11-01.0.gz 就是这种，
        // 漏掉它会走到「编辑器 → 二进制只读」，用户反馈「压缩包怎么不排序解压」
        assert_eq!(archive_kind("yudao-server.log.2026-11-01.0.gz"), Some("gzip"));
        assert_eq!(archive_kind("a.GZ"), Some("gzip"));
        assert_eq!(archive_kind("a.bz2"), Some("bzip2"));
        assert_eq!(archive_kind("a.xz"), Some("xz"));
        assert_eq!(archive_kind("a.zst"), Some("zstd"));
        assert_eq!(archive_kind("app.log"), None);
    }

    #[test]
    fn extract_command_quotes_paths() {
        let cmd = build_extract_command("/srv/my app", "it's a.zip", "zip");
        assert!(cmd.contains("unzip -o -q"), "{}", cmd);
        assert!(cmd.contains("cd '/srv/my app'"), "{}", cmd);
        assert!(
            cmd.contains("'it'\\''s a.zip'"),
            "目录/文件名的单引号必须转义: {}",
            cmd
        );
        let t = build_extract_command("/opt", "x.tar.gz", "tgz");
        assert!(t.contains("tar -xzf"), "{}", t);
        // 单文件 gzip 解压必须保留原包（-k），否则解压完压缩包消失
        let g = build_extract_command("/var/log", "a.log.0.gz", "gzip");
        assert!(g.contains("gzip -dk --"), "{}", g);
        assert!(g.contains("cd '/var/log'"), "{}", g);
    }

    #[test]
    fn remote_path_validation_rejects_traversal_and_root() {
        assert!(validate_remote_path("/tmp/a.zip").is_ok());
        assert!(validate_remote_path("").is_err());
        assert!(validate_remote_path("/").is_err());
        assert!(validate_remote_path("relative/a.zip").is_err());
        assert!(validate_remote_path("/tmp/../etc/a.zip").is_err());
        // 只作用于文件本身，层级 1 是合法输入（与删除类规则区分）
        assert!(validate_remote_path("/a.zip").is_ok());
    }
}

#[cfg(test)]
mod form_conn_override_tests {
    use super::*;

    fn cfg(password: Option<&str>, key: Option<&str>) -> ssh::SshServerConfig {
        ssh::SshServerConfig {
            id: "s1".to_string(),
            name: "生产机".to_string(),
            host: "10.0.0.1".to_string(),
            port: 22,
            username: "root".to_string(),
            password: password.map(|s| s.to_string()),
            ssh_key_path: key.map(|s| s.to_string()),
        }
    }

    /// 编辑既有服务器时前端密码框为空：连接参数可用表单新值，**凭据必须仍来自库**。
    ///
    /// 回归背景（2026-11-12 GUI 实测）：桌面端 `testConnection` 不传 serverId，
    /// 后端只能拿空密码当"手工配置"，于是「终端/SFTP 能连，测试连接报
    /// 没有可用的认证方式」。修复后前端传 serverId，这里锁住后端合并语义。
    #[test]
    fn form_overrides_connection_params_but_never_credentials() {
        let mut c = cfg(Some("stored-secret"), None);
        apply_form_conn_overrides(
            &mut c,
            &json!({
                "host": "10.0.0.9",
                "port": 2222,
                "username": "deploy",
                // 表单里的空凭据不得覆盖库中值
                "password": "",
                "sshKeyPath": "",
            }),
        );
        assert_eq!(c.host, "10.0.0.9", "改了主机要按新主机测");
        assert_eq!(c.port, 2222);
        assert_eq!(c.username, "deploy");
        assert_eq!(
            c.password.as_deref(),
            Some("stored-secret"),
            "密码只能来自库；表单空值覆盖会导致必失败"
        );
        assert!(c.ssh_key_path.is_none());
    }

    #[test]
    fn empty_or_invalid_form_values_do_not_clobber_db_values() {
        let mut c = cfg(None, Some("/home/u/.ssh/id_ed25519"));
        apply_form_conn_overrides(
            &mut c,
            &json!({ "host": "   ", "port": 0, "username": "" }),
        );
        assert_eq!(c.host, "10.0.0.1");
        assert_eq!(c.port, 22);
        assert_eq!(c.username, "root");
        assert_eq!(c.ssh_key_path.as_deref(), Some("/home/u/.ssh/id_ed25519"));

        // 端口越界/非数字忽略，不能让非法值进入连接配置
        apply_form_conn_overrides(&mut c, &json!({ "port": 70000 }));
        assert_eq!(c.port, 22);
        apply_form_conn_overrides(&mut c, &json!({ "port": "2222" }));
        assert_eq!(c.port, 22);
    }

    #[test]
    fn key_auth_server_keeps_stored_key_when_form_sends_none() {
        let mut c = cfg(None, Some("/k"));
        apply_form_conn_overrides(&mut c, &json!({ "host": "h2" }));
        assert_eq!(c.host, "h2");
        assert_eq!(c.ssh_key_path.as_deref(), Some("/k"), "密钥路径只能来自库");
        assert!(c.password.is_none());
    }
}

#[cfg(test)]
mod upload_resume_tests {
    use super::*;

    // ============ md5 三态回归（2026-12-16） ============

    /// 「无法判定」绝不能序列化成 `false`（= 无工具）之外的东西，更不能是 true。
    ///
    /// 历史缺陷模式：`verified.ok()` 把 `Err`（内容不一致）与 `Ok(false)`
    /// （无工具）压成同一个 `None`，调用方无法区分「校验过」和「校验失败」，
    /// 损坏的文件因此带着成功名义流到下游。
    #[test]
    fn md5_check_states_are_distinguishable() {
        assert_eq!(Md5Check::Verified.as_json_flag(), Some(true));
        assert_eq!(Md5Check::NoTool.as_json_flag(), Some(false));
        assert_eq!(
            Md5Check::Indeterminate("exec failed".into()).as_json_flag(),
            None,
            "无法判定必须是 None，不能被当成通过或没有工具"
        );
        // 三种状态两两不等（防止将来给枚举加变体时误合并）
        assert_ne!(Md5Check::Verified, Md5Check::NoTool);
        assert_ne!(Md5Check::Verified, Md5Check::Indeterminate("x".into()));
        assert_ne!(Md5Check::NoTool, Md5Check::Indeterminate("x".into()));
    }

    /// 只有传输层错误可重试：文件不存在/权限拒绝不该白等 4 轮。
    #[test]
    fn retryable_upload_errors_are_transport_only() {
        // 实测过的真实错误必须可重试
        assert!(is_retryable_upload_error(
            "写入远程文件失败: [Session(-13)] Timed out waiting on socket"
        ));
        assert!(is_retryable_upload_error("SSH 连接已断开"));
        assert!(is_retryable_upload_error("socket write error"));
        // 这些重试也没用
        assert!(!is_retryable_upload_error("打开本地文件失败: No such file or directory"));
        assert!(!is_retryable_upload_error("上传内容校验失败：本地 md5=… 远端 md5=…"));
    }

    /// shell 引号转义必须挡住单引号（远端路径来自用户输入）。
    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote_arg("/tmp/a b.jar"), "'/tmp/a b.jar'");
        assert_eq!(shell_quote_arg("/tmp/x'y"), "'/tmp/x'\\''y'");
        // 转义后不能再有可闭合的裸单引号
        let q = shell_quote_arg("'; rm -rf /; echo '");
        assert!(q.starts_with("'"));
        assert!(q.ends_with("'"));
        assert!(q.contains("\\'"));
    }
}
