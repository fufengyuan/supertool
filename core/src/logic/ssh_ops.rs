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
    pub async fn sftp_list_dir(&self, server_id: &str, remote_path: &str) -> Result<Value, String> {
        let sid = server_id.to_string();
        let rp = remote_path.to_string();
        let files = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.list_remote_dir(&sid, &rp))
            .await?;
        Ok(json!({"success": true, "files": files}))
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
            // 文件 → 单文件上传
            let sid = server_id.to_string();
            let lp = local_path.to_string();
            let rp = remote_path.to_string();
            let size = self
                .run_ssh_with_retry(server_id, move |ssh| ssh.upload_file(&sid, &lp, &rp))
                .await?;
            Ok(json!({"success": true, "data": {"bytesUploaded": size, "remotePath": remote_path}}))
        }
    }
    /// SFTP: 上传文件到远程，带进度回调（通过 progress_cb 上报已上传/总字节数）
    pub async fn sftp_upload_to_remote_with_progress(
        &self,
        server_id: &str,
        local_path: &str,
        remote_path: &str,
        progress_cb: std::sync::Arc<dyn Fn(u64, u64) + Send + Sync>,
    ) -> Result<Value, String> {
        let sid = server_id.to_string();
        let lp = local_path.to_string();
        let rp = remote_path.to_string();
        let ssh = self.clone_ssh();
        let result = tokio::task::spawn_blocking(move || {
            ssh.upload_file_with_progress(&sid, &lp, &rp, Some(&|d, t| progress_cb(d, t)))
        })
        .await
        .map_err(|e| format!("SSH 操作失败: {}", e))?;
        let size = result?;
        Ok(json!({"success": true, "data": {"bytesUploaded": size, "remotePath": remote_path}}))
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
