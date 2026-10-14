use crate::db::ApiResponse;
use crate::db::nginx::{
    NginxBasicSetting, NginxCert, NginxDenyAllow, NginxHttpParam, NginxLocation, NginxParam,
    NginxPassword, NginxServer, NginxStream, NginxTemplate, NginxUpstream, NginxUpstreamServer,
};
use crate::logic::CoreService;
use crate::logic::nginx_generator::{NginxConfigResult, NginxSubFile};
use crate::logic::ssh::SshServerConfig;

#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
pub struct NginxTestResult {
    pub passed: bool,
    pub message: String,
}

#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
pub struct NginxDeployResult {
    pub success: bool,
    #[serde(rename = "backupPath")]
    pub backup_path: String,
    pub message: String,
}

/// Escape a path for safe use in shell single quotes
fn shell_escape_path(path: &str) -> String {
    path.replace('\'', "'\\''")
}

/// 校验「删除远程路径」是否安全（供 SFTP 删除等破坏性操作复用）。
///
/// 与 `validate_clean_dir` 同源风险：`rm -rf '<path>'` 中若 path 为 `/`、空串、
/// 或仅含 `/`，都会造成灾难性后果。SFTP 删除的路径虽来自文件列表（正常不会是
/// 这些值），但**服务端不能假设调用方总是正确**——加一道校验成本极低，
/// 而漏掉的代价是删掉整台服务器。
///
/// 规则：非空、绝对路径、非根、层级 ≥ 2、不含 `..`。
/// 返回归一化后的安全路径（去掉尾部 `/`），或拒绝原因。
pub fn validate_delete_path(path: &str) -> Result<String, String> {
    // ⚠️ 仅供**回归验证**用的开关。
    //
    // 验证"护栏测试确实在测护栏"的做法：把此常量临时改成 `false` 并运行
    // `delete_guard_tests` / `disk_cleaner_web_tests` —— 相关用例**必须全部失败**。
    // 若仍然通过，说明断言的是"操作失败"而非"被护栏拒绝"，
    // 那它会在真正无护栏的环境（如 Linux root）里假通过
    // （见 CLAUDE.md 第 18 条）。
    const GUARD_ENABLED: bool = true;
    if !GUARD_ENABLED {
        return Ok(path.trim().trim_end_matches('/').to_string());
    }
    let normalized = path.trim();
    if normalized.is_empty() {
        return Err("拒绝删除：路径不能为空".to_string());
    }
    if !normalized.starts_with('/') {
        return Err(format!("拒绝删除：路径必须是绝对路径（收到 '{}'）", normalized));
    }
    // 归一化尾部斜杠后再判断根目录（"/"、"//" 都属根）
    let stripped = normalized.trim_end_matches('/');
    if stripped.is_empty() {
        return Err("拒绝删除：不能删除根目录".to_string());
    }
    let depth = stripped.split('/').filter(|s| !s.is_empty()).count();
    if depth < 2 {
        return Err(format!(
            "拒绝删除：路径 '{}' 层级过浅（至少需两级，如 /var/www），避免误删系统目录",
            stripped
        ));
    }
    if stripped.split('/').any(|seg| seg == "..") {
        return Err("拒绝删除：路径不能包含 '..'".to_string());
    }
    Ok(stripped.to_string())
}

/// 校验「清空 webroot」的目标目录是否安全。
///
/// 存在的意义：`rm -rf '<dir>'/*` 在 dir 归一化后为空串时，shell 会把
/// `''/*` 展开成 `/*`（绝对路径），等于清空整台服务器。而 `"/"`、`"//"`、`""`
/// 归一化后都是空串——必须在**归一化之后**校验，只查原始值是否为空是不够的
/// （`"/"` 不是空串，却同样危险）。
///
/// 规则：必须是非空绝对路径，且层级 ≥ 2（拒绝 `/`、`/tmp` 这类过浅路径）。
/// 返回归一化后的安全路径，或说明拒绝原因。
pub fn validate_clean_dir(dir: &str) -> Result<String, String> {
    let normalized = dir.trim().trim_end_matches('/');
    if normalized.is_empty() {
        return Err("拒绝清空：目标目录不能是根目录或空".to_string());
    }
    if !normalized.starts_with('/') {
        return Err("拒绝清空：目标目录必须是绝对路径".to_string());
    }
    let depth = normalized.split('/').filter(|s| !s.is_empty()).count();
    if depth < 2 {
        return Err(format!(
            "拒绝清空：目标目录 '{}' 层级过浅（至少需两级，如 /var/www/site），避免误删系统目录",
            normalized
        ));
    }
    // 拒绝含 ".." 的路径（避免 /var/www/../../etc 这类穿越）
    if normalized.split('/').any(|seg| seg == "..") {
        return Err("拒绝清空：目标目录不能包含 '..'".to_string());
    }
    Ok(normalized.to_string())
}


// ============ 证书凭据加解密（ACME）============
//
// ACME DNS 服务商的 API Key/Secret 是高敏感凭据，与 SSH 密码同等对待：
// 落库前 AES-256-GCM 加密，返回前端前解密。列表中只加密非空字段，
// 避免把「未填写」写成密文空串而污染判断。

/// 加密 cert 上所有非空凭据字段（原地修改）
fn encrypt_cert_secrets(cert: &mut NginxCert) -> Result<(), String> {
    for field in crate::db::nginx::CERT_SECRET_FIELDS {
        let cur = cert.secret_by_name(field).unwrap_or_default().to_string();
        if cur.is_empty() {
            continue;
        }
        let encrypted = crate::encryption::encrypt_password_sync(&cur)
            .map_err(|e| format!("加密凭据 {} 失败: {}", field, e))?;
        cert.set_secret_by_name(field, encrypted);
    }
    Ok(())
}

/// 解密 cert 上的凭据字段（原地修改）。
/// `try_decrypt_password` 对明文与密文都安全，因此兼容历史明文数据。
fn decrypt_cert_secrets(cert: &mut NginxCert) {
    for field in crate::db::nginx::CERT_SECRET_FIELDS {
        let cur = cert.secret_by_name(field).unwrap_or_default().to_string();
        if cur.is_empty() {
            continue;
        }
        let plain = crate::encryption::try_decrypt_password(&cur);
        cert.set_secret_by_name(field, plain);
    }
}

// ============ Nginx 命令配置（P0-3）============
//
// nginx 二进制路径 / nginx -t / reload 命令原先硬编码在 nginx.rs 中，
// 导致 Docker、自定义 prefix、Windows 等非标准安装无法使用。
// 这里改用 nginx_basic_settings 的保留键（大小写/分隔符不敏感），
// 未配置时回退到原有硬编码默认值，保证向后兼容。

/// nginx 命令配置（含默认值回退）
#[derive(Debug, Clone)]
struct NginxCmdConfig {
    /// reload 命令；空 → 默认 "systemctl reload nginx 2>&1 || nginx -s reload 2>&1"
    reload_cmd: String,
    /// nginx -t 命令前缀（二进制路径）；空 → 默认 "nginx"
    exe: String,
    /// nginx prefix（`-p` 参数）。为空则不加 `-p`。
    ///
    /// 关键：`include mime.types;` 这类相对路径，nginx 是按 **prefix**
    /// 解析的（编译时 `--prefix`，默认 /usr/local/nginx），不是按 `-c` 所在目录。
    /// 自编译安装 / Docker / 自定义 prefix 场景下，若不显式传 `-p`，
    /// 相对 include 会指向错误位置导致 `nginx -t` 失败。
    /// 参考端即通过 `-p nginxDir` 规避（ConfController.java:186,244,337）。
    prefix: Option<String>,
}

impl NginxCmdConfig {
    fn from_settings(settings: &[NginxBasicSetting]) -> Self {
        let lookup = |keys: &[&str]| -> Option<String> {
            settings
                .iter()
                .find(|s| {
                    let norm: String = s
                        .name
                        .trim()
                        .to_lowercase()
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .collect();
                    keys.iter().any(|k| norm == *k)
                })
                .map(|s| s.value.trim().to_string())
                .filter(|v| !v.is_empty())
        };

        Self {
            reload_cmd: lookup(&["nginxreloadcmd", "reloadcmd"])
                .unwrap_or_else(|| "systemctl reload nginx 2>&1 || nginx -s reload 2>&1".to_string()),
            exe: lookup(&["nginxexe", "nginxbinary", "nginxbin"]).unwrap_or_else(|| "nginx".to_string()),
            prefix: lookup(&["nginxprefix", "nginxdir", "nginxhome"]),
        }
    }

    /// 构造 nginx -t 命令
    fn test_cmd(&self, safe_path: &str) -> String {
        format!("{} -t -c '{}'{} 2>&1", self.exe, safe_path, self.prefix_arg())
    }

    /// 主文件 + conf.d 启用时的 reload 命令
    fn reload(&self) -> &str {
        &self.reload_cmd
    }

    /// `-p <prefix>` 参数（含前导空格）；未配置则返回空串
    fn prefix_arg(&self) -> String {
        match &self.prefix {
            Some(p) => format!(" -p '{}'", shell_escape_path(p)),
            None => String::new(),
        }
    }
}

impl CoreService {
    /// Nginx 写入类操作的统一审批门禁（**执行前**强制，无法被调用方绕过）。
    ///
    /// 两个独立维度，任一命中且未显式确认即拒绝：
    ///   1. 模块级 `nginx_requires_approval`——Nginx 页面「部署需审批」总开关；
    ///   2. 服务器级 `servers.requiresApproval`——用户按服务器标记「这是生产」。
    ///
    /// 为什么放在 core 而不是各调用方（CLI / GUI / MCP）：
    /// 这两层检查原先分散在 CLI 与 Tauri 命令里各自实现，结果 CLI 只查了第 1 层、
    /// 漏了第 2 层，对已标记生产的机器仍能写入（2026-10 实际发生）。
    /// 「每个调用方各自记得检查」是不可靠的——放这里，新增调用方自动被覆盖。
    ///
    /// `confirmed = Some(true)` 表示调用方已获用户明确确认（GUI 的二次确认弹窗），
    /// 此时放行；CLI 无交互入口，恒传 None。
    async fn ensure_nginx_write_allowed(
        &self,
        server_ids: &[String],
        confirmed: Option<bool>,
        interactive: bool,
    ) -> Result<(), String> {
        if confirmed == Some(true) {
            return Ok(());
        }
        // 交互路径（GUI，人在操作）只受模块级开关约束，不受服务器级标记约束——
        // 后者语义是「禁止**自动化**碰生产机」。若连 GUI 一起拦，用户会看到
        // 「请在 GUI 中确认」而 GUI 同样拒绝，形成无法部署的死循环
        // （2026-10 在 CICD 路径上引入过该回归，此处一并规避）。
        if interactive {
            let module_on = self
                .get_setting("nginx_requires_approval")
                .await
                .ok()
                .and_then(|v| v.as_str().map(|s| s == "true"))
                .unwrap_or(false);
            if module_on {
                return Err("Nginx 已开启部署审批（生产环境），请确认后重试。".to_string());
            }
            return Ok(());
        }
        // 第 1 层：模块级总开关
        let module_on = self
            .get_setting("nginx_requires_approval")
            .await
            .ok()
            .and_then(|v| v.as_str().map(|s| s == "true"))
            .unwrap_or(false);
        if module_on {
            return Err("Nginx 已开启部署审批（生产环境），请确认后重试。".to_string());
        }
        // 第 2 层：服务器级标记
        for id in server_ids {
            let found: Option<(String, bool)> = self.db_read(|conn| {
                conn.query_row(
                    "SELECT name, requiresApproval FROM servers WHERE id = ?1",
                    rusqlite::params![id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)),
                )
                .ok()
            })?;
            if let Some((name, true)) = found {
                return Err(format!(
                    "服务器「{}」已标记为生产环境需审批，CLI/自动写入禁止操作。请在 GUI 中确认后重试。",
                    name
                ));
            }
        }
        Ok(())
    }

    /// 读取指定 preset 的 nginx 命令配置（未配置则回退默认值）
    fn nginx_cmd_config(&self, preset_id: &str) -> NginxCmdConfig {
        let pid = preset_id.to_string();
        let settings = self
            .db_read(move |conn| crate::db::nginx::get_basic_settings_by_preset(conn, &pid))
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default();
        NginxCmdConfig::from_settings(&settings)
    }

    /// 从 config_path 反查 preset（部署链路只有 path，没有 preset_id）
    fn preset_id_by_config_path(&self, server_id: &str, config_path: &str) -> Option<String> {
        if config_path.is_empty() {
            return None;
        }
        let sid = server_id.to_string();
        let path = config_path.to_string();
        let presets = self.with_db(crate::db::nginx::get_all_nginx_presets);
        presets
            .data
            .unwrap_or_default()
            .into_iter()
            .find(|p| {
                p.config_path == path
                    && (p.server_id.is_empty() || p.server_id == sid || sid.is_empty())
            })
            .map(|p| p.id)
    }

    /// 按 config_path 取命令配置；查不到 preset 时用默认值
    fn nginx_cmd_config_for_path(&self, server_id: &str, config_path: &str) -> NginxCmdConfig {
        match self.preset_id_by_config_path(server_id, config_path) {
            Some(pid) => self.nginx_cmd_config(&pid),
            None => NginxCmdConfig::from_settings(&[]),
        }
    }

    /// Fetch nginx config content from remote server
    pub async fn fetch_nginx_config(
        &self,
        server_id: &str,
        config_path: &str,
    ) -> Result<ApiResponse<String>, String> {
        // Ensure SSH connection before operation
        self.ensure_ssh_connected(server_id).await?;

        let sid = server_id.to_string();
        let safe_path = shell_escape_path(config_path);
        let result = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.exec_command(&sid, &format!("cat '{}' 2>&1", safe_path))
            })
            .await?;
        if !result.success {
            return Ok(ApiResponse::err(format!(
                "读取配置失败: {}",
                result.output.trim()
            )));
        }
        if result.output.trim().is_empty() {
            return Ok(ApiResponse::err("配置文件为空".to_string()));
        }
        Ok(ApiResponse::ok(result.output))
    }

    /// Test nginx config on remote server (nginx -t -c <path>)
    /// Uses an independent SSH connection (not from pool) to avoid conflicts with terminal sessions
    pub async fn test_nginx_config(
        &self,
        server_id: &str,
        config_path: &str,
    ) -> Result<ApiResponse<NginxTestResult>, String> {
        let server = self.get_server_by_id(server_id).await?;
        let config = Self::value_to_ssh_config(server_id, &server)?;
        let safe_path = shell_escape_path(config_path);
        let cmd = self.nginx_cmd_config_for_path(server_id, config_path).test_cmd(&safe_path);

        let ssh = self.ssh.clone();
        let cmds = vec![cmd.clone()];
        let results = tokio::task::spawn_blocking(move || {
            ssh.exec_commands_independent(&config, &cmds)
        })
        .await
        .map_err(|e| format!("SSH 操作失败: {}", e))??;

        let result = results.get(&cmd).ok_or("未获取到执行结果")?;
        let output = result.output.clone();
        let passed = output.contains("syntax is ok") || output.contains("test is successful");
        Ok(ApiResponse::ok(NginxTestResult { passed, message: output }))
    }

    /// Test a new nginx config content by writing to a temp file and running nginx -t
    /// Uses an independent SSH connection (not from pool) — all 3 steps on one ephemeral connection
    pub async fn test_nginx_config_content(
        &self,
        server_id: &str,
        config_path: &str,
        content: &str,
    ) -> Result<ApiResponse<NginxTestResult>, String> {
        let server = self.get_server_by_id(server_id).await?;
        let config = Self::value_to_ssh_config(server_id, &server)?;

        let test_path = format!("{}.test", config_path);
        let safe_test_path = shell_escape_path(&test_path);

        let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, content);
        let cmd_write = format!("printf '%s' '{}' | base64 -d > '{}' 2>&1", encoded, safe_test_path);
        let cmd_test = self.nginx_cmd_config_for_path(server_id, config_path).test_cmd(&safe_test_path);
        let cmd_clean = format!("rm -f '{}' 2>&1", safe_test_path);

        let ssh = self.ssh.clone();
        let cmds = vec![cmd_write.clone(), cmd_test.clone(), cmd_clean.clone()];
        let results = tokio::task::spawn_blocking(move || {
            ssh.exec_commands_independent(&config, &cmds)
        })
        .await
        .map_err(|e| format!("SSH 操作失败: {}", e))??;

        // Check write result
        let write_result = results.get(&cmd_write).ok_or("未获取到写入结果")?;
        if !write_result.success {
            return Ok(ApiResponse::err(format!(
                "写入临时文件失败: {}",
                write_result.output.trim()
            )));
        }

        // Check test result
        let test_result = results.get(&cmd_test).ok_or("未获取到测试结果")?;
        let output = test_result.output.clone();
        let passed = output.contains("syntax is ok") || output.contains("test is successful");

        Ok(ApiResponse::ok(NginxTestResult { passed, message: output }))
    }

    /// Convert a serde_json::Value (from get_server_by_id) to SshServerConfig
    fn value_to_ssh_config(server_id: &str, server: &serde_json::Value) -> Result<SshServerConfig, String> {
        let obj = server.as_object().ok_or_else(|| format!("未找到服务器: {}（可用 stool server list 核对 id）", server_id))?;
        Ok(SshServerConfig {
            id: server_id.to_string(),
            name: obj.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            host: obj.get("host").and_then(|v| v.as_str()).ok_or("缺少 host")?.to_string(),
            port: obj.get("port").and_then(|v| v.as_u64()).unwrap_or(22) as u32,
            username: obj.get("username").and_then(|v| v.as_str()).ok_or("缺少 username")?.to_string(),
            password: obj.get("password").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            ssh_key_path: obj.get("sshKeyPath").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()),
        })
    }

    /// Deploy nginx config: backup → write → test → reload (with auto-rollback)
    pub async fn deploy_nginx_config(
        &self,
        server_id: &str,
        config_path: &str,
        content: &str,
        confirmed: Option<bool>,
    ) -> Result<ApiResponse<NginxDeployResult>, String> {
        self.deploy_nginx_config_ex(server_id, config_path, content, confirmed, false)
            .await
    }

    /// `deploy_nginx_config` 的完整版，`interactive` 表示「调用方是人工交互路径」
    /// （GUI）。服务器级审批只拦非交互调用方，详见 `ensure_nginx_write_allowed`。
    pub async fn deploy_nginx_config_ex(
        &self,
        server_id: &str,
        config_path: &str,
        content: &str,
        confirmed: Option<bool>,
        interactive: bool,
    ) -> Result<ApiResponse<NginxDeployResult>, String> {
        // 审批门禁必须在任何写入之前（校验不过不产生任何副作用）
        self.ensure_nginx_write_allowed(&[server_id.to_string()], confirmed, interactive)
            .await?;
        // Ensure SSH connection before operation
        self.ensure_ssh_connected(server_id).await?;

        let sid = server_id.to_string();
        let safe_path = shell_escape_path(config_path);
        let ts = chrono::Utc::now().format("%Y%m%d%H%M%S%3f").to_string();
        let backup_path = format!("{}.bak.{}", config_path, ts);
        let safe_backup = shell_escape_path(&backup_path);

        // 1. Backup current config
        let sid2 = sid.clone();
        let sp2 = safe_path.clone();
        let sb2 = safe_backup.clone();
        let backup_result = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.exec_command(&sid2, &format!("cp '{}' '{}' 2>&1", sp2, sb2))
            })
            .await?;
        if !backup_result.success {
            return Ok(ApiResponse::err(format!(
                "备份失败: {}",
                backup_result.output.trim()
            )));
        }

        // 2. Write new config via base64 to avoid shell escaping issues
        let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, content);
        let sid3 = sid.clone();
        let sp3 = safe_path.clone();
        let write_result = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.exec_command(
                    &sid3,
                    &format!("printf '%s' '{}' | base64 -d > '{}' 2>&1", encoded, sp3),
                )
            })
            .await?;
        if !write_result.success {
            // Rollback: restore backup
            let sid_rb = sid.clone();
            let sb_rb = safe_backup.clone();
            let sp_rb = safe_path.clone();
            let rb_result = self
                .run_ssh_blocking(move |ssh| {
                    ssh.exec_command(&sid_rb, &format!("cp '{}' '{}' 2>&1", sb_rb, sp_rb))
                })
                .await?;
            return Ok(ApiResponse::err(format!(
                "写入失败: {}. 回滚: {}",
                write_result.output.trim(),
                if rb_result.success {
                    "成功"
                } else {
                    "也失败"
                }
            )));
        }

        // 3. Test new config（二进制路径可配置）
        let cmd_cfg = self.nginx_cmd_config_for_path(server_id, config_path);
        let test_cmd = cmd_cfg.test_cmd(&safe_path);
        let sid4 = sid.clone();
        let tc4 = test_cmd.clone();
        let test_result = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid4, &tc4))
            .await?;
        if !test_result.output.contains("syntax is ok")
            && !test_result.output.contains("test is successful")
        {
            // Rollback: restore backup
            let sid5 = sid.clone();
            let sb5 = safe_backup.clone();
            let sp5 = safe_path.clone();
            let rb_result = self
                .run_ssh_blocking(move |ssh| {
                    ssh.exec_command(&sid5, &format!("cp '{}' '{}' 2>&1", sb5, sp5))
                })
                .await?;
            return Ok(ApiResponse::err(format!(
                "nginx -t 检测失败: {}. 回滚: {}",
                test_result.output.trim(),
                if rb_result.success {
                    "成功"
                } else {
                    "也失败"
                }
            )));
        }

        // 4. Reload nginx（命令可配置，默认 systemctl 优先、回退 nginx -s）
        let reload_cmd = cmd_cfg.reload().to_string();
        let sid6 = sid.clone();
        let reload_result = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid6, &reload_cmd))
            .await?;

        Ok(ApiResponse::ok(NginxDeployResult {
            success: true,
            backup_path,
            message: format!("配置已部署。重载: {}", reload_result.output.trim()),
        }))
    }

    pub async fn deploy_nginx_config_decomposed(
        &self,
        server_id: &str,
        config_path: &str,
        main_content: &str,
        sub_files: Vec<NginxSubFile>,
    ) -> Result<ApiResponse<NginxDeployResult>, String> {
        self.ensure_ssh_connected(server_id).await?;

        let sid = server_id.to_string();
        let safe_path = shell_escape_path(config_path);
        let ts = chrono::Utc::now().format("%Y%m%d%H%M%S%3f").to_string();
        let backup_path = format!("{}.bak.{}", config_path, ts);
        let safe_backup = shell_escape_path(&backup_path);
        let conf_d_dir = {
            let idx = config_path.rfind('/').unwrap_or(0);
            if idx > 0 {
                format!("{}/conf.d", &config_path[..idx])
            } else {
                "/etc/nginx/conf.d".to_string()
            }
        };
        let safe_conf_d = shell_escape_path(&conf_d_dir);

        // 1. Backup current config
        let sid1 = sid.clone();
        let sp1 = safe_path.clone();
        let sb1 = safe_backup.clone();
        let backup_result = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.exec_command(&sid1, &format!("cp '{}' '{}' 2>&1", sp1, sb1))
            })
            .await?;
        if !backup_result.success {
            return Ok(ApiResponse::err(format!(
                "备份失败: {}",
                backup_result.output.trim()
            )));
        }

        // 2. Write main config via base64
        let encoded =
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, main_content);
        let sid2 = sid.clone();
        let sp2 = safe_path.clone();
        let write_result = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.exec_command(
                    &sid2,
                    &format!("printf '%s' '{}' | base64 -d > '{}' 2>&1", encoded, sp2),
                )
            })
            .await?;
        if !write_result.success {
            return Ok(ApiResponse::err(format!(
                "写入主配置失败: {}",
                write_result.output.trim()
            )));
        }

        // 3. 清空并重建 conf.d（与 nginxWebUI 一致：整目录删除重建）
        //
        // 必要性：若只覆盖写入新文件，已删除的 server/upstream 会作为陈旧文件
        // 永久残留在目标机 conf.d 中，导致 nginx 继续加载已废弃的配置。
        //
        // 安全网：整目录清空是破坏性操作（会连带删除非本工具生成的文件），
        // 因此清空前先把 conf.d 整体备份到同级 conf.d.bak.<ts>/，回滚时可还原。
        let conf_d_backup = format!("{}.bak.{}", conf_d_dir, ts);
        let safe_conf_d_backup = shell_escape_path(&conf_d_backup);
        let sid3 = sid.clone();
        let sc3 = safe_conf_d.clone();
        let scb3 = safe_conf_d_backup.clone();
        let prep_result = self
            .run_ssh_with_retry(server_id, move |ssh| {
                ssh.exec_command(
                    &sid3,
                    &format!(
                        "if [ -d '{d}' ]; then cp -a '{d}' '{b}' 2>&1 || exit 1; rm -rf '{d}' 2>&1 || exit 1; fi; mkdir -p '{d}' 2>&1",
                        d = sc3,
                        b = scb3
                    ),
                )
            })
            .await?;
        if !prep_result.success {
            return Ok(ApiResponse::err(format!(
                "重建 conf.d 失败（已尝试备份到 {}）: {}",
                conf_d_backup,
                prep_result.output.trim()
            )));
        }

        // 3.5 铺设 nginx 周边基础设施文件（B-3）
        //
        // 生成配置会输出 `include mime.types;`，但此前从不铺设该文件。
        // 全新 / 精简环境（自编译安装、Docker 空镜像）下 nginx -t 会因找不到
        // mime.types 失败。参考端解压 conf.zip 铺 8 个文件（ConfService.java:1019-1021）。
        //
        // 策略：**不存在才写**——已存在则跳过，避免覆盖用户/发行版自定义内容。
        // 单个文件失败不中断部署（辅助文件缺失只影响特定指令可用性）。
        {
            let aux_dir = {
                let idx = config_path.rfind('/').unwrap_or(0);
                if idx > 0 {
                    config_path[..idx].to_string()
                } else {
                    "/etc/nginx".to_string()
                }
            };
            let aux_cmd = crate::logic::nginx_aux::NGINX_AUX_FILES
                .iter()
                .map(|(name, content)| {
                    let dest = shell_escape_path(&format!("{}/{}", aux_dir, name));
                    crate::logic::nginx_aux::write_if_absent_cmd(&dest, content)
                })
                .collect::<Vec<_>>()
                .join("; ");

            let sid_aux = sid.clone();
            let _ = self
                .run_ssh_with_retry(server_id, move |ssh| {
                    ssh.exec_command(&sid_aux, &aux_cmd)
                })
                .await;
        }

        for sub in &sub_files {
            let sid_sub = sid.clone();
            let encoded_sub =
                base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &sub.content);
            let safe_sub_path = shell_escape_path(&format!("{}/{}", conf_d_dir, sub.filename));
            let write_sub = self
                .run_ssh_with_retry(server_id, move |ssh| {
                    ssh.exec_command(
                        &sid_sub,
                        &format!(
                            "printf '%s' '{}' | base64 -d > '{}' 2>&1",
                            encoded_sub, safe_sub_path
                        ),
                    )
                })
                .await?;
            if !write_sub.success {
                // 子文件写入失败：回滚主配置 + conf.d，避免半成品残留
                let sid_rb = sid.clone();
                let sb_rb = safe_backup.clone();
                let sp_rb = safe_path.clone();
                let sc_rb = safe_conf_d.clone();
                let scb_rb = safe_conf_d_backup.clone();
                let _ = self
                    .run_ssh_blocking(move |ssh| {
                        ssh.exec_command(
                            &sid_rb,
                            &format!(
                                "cp '{sb}' '{sp}' 2>&1; if [ -d '{scb}' ]; then rm -rf '{sc}' 2>&1; cp -a '{scb}' '{sc}' 2>&1; fi",
                                sb = sb_rb,
                                sp = sp_rb,
                                scb = scb_rb,
                                sc = sc_rb
                            ),
                        )
                    })
                    .await;
                return Ok(ApiResponse::err(format!(
                    "写入子文件 {} 失败: {}（已回滚）",
                    sub.filename,
                    write_sub.output.trim()
                )));
            }
        }

        // 4. Test with nginx -t（二进制路径可配置）
        let cmd_cfg = self.nginx_cmd_config_for_path(server_id, config_path);
        let test_cmd = cmd_cfg.test_cmd(&safe_path);
        let sid4 = sid.clone();
        let tc4 = test_cmd.clone();
        let test_result = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid4, &tc4))
            .await?;
        if !test_result.output.contains("syntax is ok")
            && !test_result.output.contains("test is successful")
        {
            // Rollback: 主配置 + conf.d 一并还原（子文件不回滚会导致坏配置残留）
            let sid5 = sid.clone();
            let sb5 = safe_backup.clone();
            let sp5 = safe_path.clone();
            let sc5 = safe_conf_d.clone();
            let scb5 = safe_conf_d_backup.clone();
            let rb = self
                .run_ssh_blocking(move |ssh| {
                    ssh.exec_command(
                        &sid5,
                        &format!(
                            "cp '{sb}' '{sp}' 2>&1; if [ -d '{scb}' ]; then rm -rf '{sc}' 2>&1; cp -a '{scb}' '{sc}' 2>&1; fi",
                            sb = sb5,
                            sp = sp5,
                            scb = scb5,
                            sc = sc5
                        ),
                    )
                })
                .await;
            let rb_ok = rb.map(|r| r.success).unwrap_or(false);
            return Ok(ApiResponse::err(format!(
                "nginx -t 检测失败: {}. 回滚(主配置+conf.d): {}",
                test_result.output.trim(),
                if rb_ok { "成功" } else { "失败，请手工检查" }
            )));
        }

        // 5. Reload nginx（命令可配置）
        let reload_cmd = cmd_cfg.reload().to_string();
        let sid6 = sid.clone();
        let reload_result = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid6, &reload_cmd))
            .await?;

        Ok(ApiResponse::ok(NginxDeployResult {
            success: true,
            backup_path,
            message: format!(
                "配置已部署 ({}个子文件)。重载: {}",
                sub_files.len(),
                reload_result.output.trim()
            ),
        }))
    }

    /// Rollback nginx config from a backup path
    pub async fn rollback_nginx_config(
        &self,
        server_id: &str,
        config_path: &str,
        backup_path: &str,
    ) -> Result<ApiResponse<String>, String> {
        // Ensure SSH connection before operation
        self.ensure_ssh_connected(server_id).await?;

        let sid = server_id.to_string();
        let safe_path = shell_escape_path(config_path);
        let safe_backup = shell_escape_path(backup_path);
        // nginx -t / reload 命令均可配置
        let cmd_cfg = self.nginx_cmd_config_for_path(server_id, config_path);
        let test_cmd = cmd_cfg.test_cmd(&safe_path);
        let reload_cmd = cmd_cfg.reload();
        let cmd = format!(
            "cp '{}' '{}' 2>&1 && {} && ({})",
            safe_backup, safe_path, test_cmd, reload_cmd
        );
        let result = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid, &cmd))
            .await?;
        if result.output.contains("syntax is ok") || result.output.contains("test is successful") {
            Ok(ApiResponse::ok(result.output))
        } else {
            Ok(ApiResponse::err(format!(
                "回滚失败: {}",
                result.output.trim()
            )))
        }
    }

    /// 仅执行 nginx 重载（配置未变、但外部文件如证书更新后使用）。
    ///
    /// 复用 Nginx 命令配置：可配置 reload 命令 + `-p` 前缀。
    /// 先 `nginx -t` 校验，通过才 reload，避免把可用服务重载进坏状态。
    pub async fn reload_nginx_for_server(
        &self,
        server_id: &str,
    ) -> Result<ApiResponse<String>, String> {
        self.ensure_ssh_connected(server_id).await?;

        // 找该服务器上某个 preset 的配置路径，用于 nginx -t；没有就用裸 reload
        let cfg_path = {
            let sid = server_id.to_string();
            self.with_db(move |db| {
                crate::db::nginx::get_all_nginx_presets(db)
                    .data
                    .unwrap_or_default()
                    .into_iter()
                    .find(|p| p.server_id == sid && !p.config_path.is_empty())
                    .map(|p| p.config_path)
            })
        };

        let cmd_cfg = match &cfg_path {
            Some(path) => self.nginx_cmd_config_for_path(server_id, path),
            None => self.nginx_cmd_config_for_path(server_id, ""),
        };

        let output = match &cfg_path {
            Some(path) => {
                // 先测试再重载
                let safe_path = shell_escape_path(path);
                let test_cmd = cmd_cfg.test_cmd(&safe_path);
                let sid1 = server_id.to_string();
                let tc = test_cmd.clone();
                let test = self
                    .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid1, &tc))
                    .await?;
                if !test.output.contains("syntax is ok") && !test.output.contains("test is successful") {
                    return Ok(ApiResponse::err(format!(
                        "nginx -t 校验未通过，已跳过 reload: {}",
                        test.output.trim()
                    )));
                }
                test.output
            }
            None => String::new(),
        };

        let reload_cmd = cmd_cfg.reload().to_string();
        let sid2 = server_id.to_string();
        let reload = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid2, &reload_cmd))
            .await?;

        Ok(ApiResponse::ok(format!(
            "{}{}",
            output,
            reload.output
        )))
    }

    // ============ nginx 日志登记 ============

    pub async fn get_logs_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<crate::db::nginx::NginxLogEntry>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| {
            crate::db::nginx::get_logs_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_log(
        &self,
        l: &crate::db::nginx::NginxLogEntry,
    ) -> Result<ApiResponse<()>, String> {
        let item = l.clone();
        Ok(self.db_write(move |conn| {
            crate::db::nginx::add_nginx_log(conn, &item).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_log(
        &self,
        l: &crate::db::nginx::NginxLogEntry,
    ) -> Result<ApiResponse<()>, String> {
        let item = l.clone();
        Ok(self.db_write(move |conn| {
            crate::db::nginx::update_nginx_log(conn, &item).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_log(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let lid = id.to_string();
        Ok(self.db_write(move |conn| {
            crate::db::nginx::delete_nginx_log(conn, &lid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    /// 解析日志条目对应的服务器（自身 serverId 优先，空则回落 preset）
    pub async fn resolve_nginx_log_server(
        &self,
        log_id: &str,
    ) -> Result<ApiResponse<serde_json::Value>, String> {
        let lid = log_id.to_string();
        let item = self
            .db_read(move |conn| crate::db::nginx::get_log_by_id(conn, &lid))
            .ok()
            .and_then(|r| r.ok())
            .flatten()
            .ok_or_else(|| "日志条目不存在".to_string())?;
        let server_id = if !item.server_id.trim().is_empty() {
            item.server_id.clone()
        } else {
            let pid = item.preset_id.clone();
            self.with_db(move |db| {
                crate::db::nginx::get_all_nginx_presets(db)
                    .data
                    .unwrap_or_default()
                    .into_iter()
                    .find(|p| p.id == pid)
                    .map(|p| p.server_id)
                    .unwrap_or_default()
            })
        };
        if server_id.trim().is_empty() {
            return Ok(ApiResponse::err(
                "未指定服务器：请在日志条目上选择服务器，或为所属预设绑定服务器".to_string(),
            ));
        }
        Ok(ApiResponse::ok(serde_json::json!({
            "id": item.id,
            "name": item.name,
            "path": item.path,
            "logType": item.log_type,
            "descr": item.descr,
            "serverId": item.server_id,
            "resolvedServerId": server_id,
            "sort": item.sort,
        })))
    }

    /// 构造实时 tail 命令。
    ///
    /// **直接复用 `log_stream::build_stream_command`**（传入 file 类型的预设形状），
    /// 避免两处各自实现路径引号与 `~` 展开规则而出现不一致。
    pub fn build_nginx_log_tail_cmd(&self, path: &str, max_lines: i64) -> String {
        crate::logic::log_stream::build_stream_command(&serde_json::json!({
            "logType": "file",
            "logPath": path,
            "maxLines": max_lines.max(1),
        }))
    }

    // ============ 静态站点目录（www）============

    pub async fn get_www_dirs_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<crate::db::nginx::NginxWwwDir>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| {
            crate::db::nginx::get_www_dirs_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_www_dir(
        &self,
        w: &crate::db::nginx::NginxWwwDir,
    ) -> Result<ApiResponse<()>, String> {
        let item = w.clone();
        Ok(self.db_write(move |conn| {
            crate::db::nginx::add_nginx_www_dir(conn, &item).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_www_dir(
        &self,
        w: &crate::db::nginx::NginxWwwDir,
    ) -> Result<ApiResponse<()>, String> {
        let item = w.clone();
        Ok(self.db_write(move |conn| {
            crate::db::nginx::update_nginx_www_dir(conn, &item).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_www_dir(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let wid = id.to_string();
        Ok(self.db_write(move |conn| {
            crate::db::nginx::delete_nginx_www_dir(conn, &wid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    /// 把本地目录打包上传并解压到该静态站点目录（webroot）。
    ///
    /// 复用既有的 `sftp_upload_dir_as_zip`（本地 zip → SFTP → 远程 unzip），
    /// 与 CICD 部署同一条链路，不做重复实现。
    /// 服务器解析：条目自身 serverId 优先，空则回落 preset 的 serverId。
    pub async fn upload_nginx_www_dir(
        &self,
        id: &str,
        local_dir: &str,
    ) -> Result<ApiResponse<serde_json::Value>, String> {
        let wid = id.to_string();
        let item = self
            .db_read(move |conn| crate::db::nginx::get_www_dir_by_id(conn, &wid))
            .ok()
            .and_then(|r| r.ok())
            .flatten()
            .ok_or_else(|| "静态站点目录不存在".to_string())?;

        if item.dir.trim().is_empty() {
            return Ok(ApiResponse::err("未设置目标目录".to_string()));
        }
        if !std::path::Path::new(local_dir).is_dir() {
            return Ok(ApiResponse::err(format!("本地路径不是目录: {}", local_dir)));
        }

        // 解析服务器：自身优先，回落 preset
        let server_id = if !item.server_id.trim().is_empty() {
            item.server_id.clone()
        } else {
            let pid = item.preset_id.clone();
            let sid = self.with_db(move |db| {
                crate::db::nginx::get_all_nginx_presets(db)
                    .data
                    .unwrap_or_default()
                    .into_iter()
                    .find(|p| p.id == pid)
                    .map(|p| p.server_id)
                    .unwrap_or_default()
            });
            if sid.trim().is_empty() {
                return Ok(ApiResponse::err(
                    "未指定服务器：请在站点上选择服务器，或为所属预设绑定服务器".to_string(),
                ));
            }
            sid
        };

        self.ensure_ssh_connected(&server_id).await?;
        let uploaded = self
            .sftp_upload_dir_as_zip(&server_id, local_dir, &item.dir)
            .await?;

        // 记录最近上传时间
        let mut updated = item.clone();
        updated.last_upload_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let to_store = updated.clone();
        let _ = self.db_write(move |conn| {
            crate::db::nginx::update_nginx_www_dir(conn, &to_store).map_err(|e| e.to_string())
        });

        Ok(ApiResponse::ok(serde_json::json!({
            "success": true,
            "serverId": server_id,
            "remotePath": item.dir,
            "detail": uploaded,
        })))
    }

    /// 清空静态站点目录内容（保留目录本身）。
    /// 参考端 `clean` 即删除目录下全部文件。
    pub async fn clean_nginx_www_dir(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let wid = id.to_string();
        let item = self
            .db_read(move |conn| crate::db::nginx::get_www_dir_by_id(conn, &wid))
            .ok()
            .and_then(|r| r.ok())
            .flatten()
            .ok_or_else(|| "静态站点目录不存在".to_string())?;
        if item.dir.trim().is_empty() {
            return Ok(ApiResponse::err("未设置目标目录".to_string()));
        }

        let server_id = if !item.server_id.trim().is_empty() {
            item.server_id.clone()
        } else {
            let pid = item.preset_id.clone();
            self.with_db(move |db| {
                crate::db::nginx::get_all_nginx_presets(db)
                    .data
                    .unwrap_or_default()
                    .into_iter()
                    .find(|p| p.id == pid)
                    .map(|p| p.server_id)
                    .unwrap_or_default()
            })
        };
        if server_id.trim().is_empty() {
            return Ok(ApiResponse::err("未指定服务器，无法清理".to_string()));
        }
        self.ensure_ssh_connected(&server_id).await?;

        // 安全铁律：必须对**归一化后**的路径校验（见 validate_clean_dir 注释：
        // "/" 与 "" 归一化后都为空，而空串会让 `''/*` 展开成 `/*`）
        let normalized = match validate_clean_dir(&item.dir) {
            Ok(d) => d,
            Err(e) => return Ok(ApiResponse::err(e)),
        };
        let safe_dir = shell_escape_path(&normalized);
        // 用 `set -- ...` + `rm -rf --` 显式终止选项解析；配合上面的白名单校验，
        // 避免通配符被展开到目录之外
        let cmd = format!(
            "if [ ! -d '{d}' ]; then echo '目录不存在: {d}'; exit 1; fi; \
             find '{d}' -mindepth 1 -maxdepth 1 -exec rm -rf -- {{}} + 2>/dev/null; exit 0",
            d = safe_dir
        );
        let sid = server_id.clone();
        let res = self
            .run_ssh_with_retry(&server_id, move |ssh| ssh.exec_command(&sid, &cmd))
            .await?;
        if res.success {
            Ok(ApiResponse::ok(()))
        } else {
            Ok(ApiResponse::err(format!("清理失败: {}", res.output.trim())))
        }
    }

    // ============ ACME 签发 / 续签 ============

    /// 解析 ACME 证书对应的目标服务器 id。
    /// 优先用证书自身的 serverId；为空则回落到所属 preset 的 serverId。
    fn resolve_cert_server_id(&self, cert: &NginxCert) -> Result<String, String> {
        if !cert.server_id.trim().is_empty() {
            return Ok(cert.server_id.clone());
        }
        let pid = cert.preset_id.clone();
        let preset = self.with_db(move |db| {
            crate::db::nginx::get_all_nginx_presets(db)
                .data
                .unwrap_or_default()
                .into_iter()
                .find(|p| p.id == pid)
        });
        match preset {
            Some(p) if !p.server_id.trim().is_empty() => Ok(p.server_id),
            _ => Err("无法确定证书所在服务器：请在证书上指定服务器，或为所属预设绑定服务器".to_string()),
        }
    }

    /// 对外暴露「证书 → 目标服务器 id」的解析，供调用方做**前置门禁**。
    ///
    /// 为什么需要公开版本：CLI 的 `nginx issue/renew` 必须在真正执行前知道
    /// 「这次会写到哪台机器」，才能判断该机器是否已标记为生产（需审批）。
    /// 若只在 `issue_nginx_cert` 内部解析，门禁就没有插入点——要么重复实现
    /// 解析逻辑（两份定义易失同步），要么放到 core 里（但审批是 CLI 层策略，
    /// GUI/定时任务不应被同一规则拦）。
    ///
    /// 复用私有解析器，**不另写一份规则**。
    pub async fn cert_target_server_id(&self, cert_id: &str) -> Result<String, String> {
        let cid = cert_id.to_string();
        let cert = self
            .db_read(move |conn| crate::db::nginx::get_cert_by_id(conn, &cid))
            .ok()
            .and_then(|r| r.ok())
            .flatten()
            .ok_or_else(|| "证书不存在".to_string())?;
        self.resolve_cert_server_id(&cert)
    }

    /// 在目标机上执行一条 acme.sh 命令：流式读取输出，带墙钟超时。
    ///
    /// **刻意不使用 `run_ssh_with_retry`**：签发是非幂等操作，网络抖动触发的
    /// 自动重试会重复提交 ACME 订单，可能撞上 Let's Encrypt 速率限制。
    /// 这里失败即失败，由用户显式重试。
    async fn run_acme_command(
        &self,
        server_id: &str,
        cmd: &str,
    ) -> Result<(bool, String), String> {
        let server = self.get_server_by_id(server_id).await?;
        let config = Self::value_to_ssh_config(server_id, &server)?;

        let ssh = self.ssh.clone();
        let command = cmd.to_string();
        let start = std::time::Instant::now();

        // 区分「我方主动超时取消」与「命令自身失败」：
        // 之前用 elapsed > 阈值 反推超时，会把"恰好在超时点之后发生的连接断开"等
        // 真实错误误报成超时，误导排查方向。
        let timed_out = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let timed_out_flag = timed_out.clone();

        let output = tokio::task::spawn_blocking(move || {
            let mut collected = String::new();
            let mut out_ref = String::new();
            let res = ssh.stream_command_independent(
                &config,
                &command,
                &mut |line: &str| {
                    out_ref.push_str(line);
                    out_ref.push('\n');
                },
                &|| {
                    let t = start.elapsed().as_secs()
                        > crate::logic::nginx_acme::ACME_TIMEOUT_SECS;
                    if t {
                        timed_out_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    t
                },
            );
            collected.push_str(&out_ref);
            (res, collected)
        })
        .await
        .map_err(|e| format!("执行失败: {}", e))?;

        match output {
            (Ok(()), text) => Ok((crate::logic::nginx_acme::output_indicates_success(&text), text)),
            (Err(e), text) => {
                // 仅当确实由我方超时取消时才报「超时」；其它错误（如连接断开）
                // 即使发生在超时点附近也如实呈现，保留已收集输出便于排查
                if timed_out.load(std::sync::atomic::Ordering::SeqCst) {
                    Err(format!(
                        "acme.sh 执行超过 {}s 已中断。已收集输出:\n{}",
                        crate::logic::nginx_acme::ACME_TIMEOUT_SECS,
                        text
                    ))
                } else {
                    Err(format!("{}\n已收集输出:\n{}", e, text))
                }
            }
        }
    }

    /// 探测目标机上的 acme.sh 可执行文件路径
    pub async fn detect_acme_sh(&self, server_id: &str) -> Result<ApiResponse<String>, String> {
        self.ensure_ssh_connected(server_id).await?;
        let cmd = crate::logic::nginx_acme::detect_acme_sh_cmd();
        let sid = server_id.to_string();
        let result = self
            .run_ssh_with_retry(server_id, move |ssh| ssh.exec_command(&sid, &cmd))
            .await?;
        let path = result.output.lines().next().unwrap_or("").trim().to_string();
        if path.is_empty() {
            return Ok(ApiResponse::err(
                "目标机未找到 acme.sh，请先安装：curl https://get.acme.sh | sh -s email=you@example.com"
                    .to_string(),
            ));
        }
        Ok(ApiResponse::ok(path))
    }

    /// 申请证书（DNS 验证）：执行 acme.sh 并把产出路径写回证书记录。
    pub async fn issue_nginx_cert(&self, cert_id: &str) -> Result<ApiResponse<serde_json::Value>, String> {
        // 同证书串行：防止定时续签与手动签发同时操作同一张证书
        // （重复提交 ACME 订单可能触发速率限制，并发写会损坏 acme.sh 状态目录）
        let _guard = match crate::logic::nginx_acme::try_begin_issuance(cert_id) {
            Some(g) => g,
            None => {
                return Ok(ApiResponse::err(
                    "该证书有一次签发/续签正在进行中，请等待其完成后再试".to_string(),
                ))
            }
        };
        let cid = cert_id.to_string();
        let cid2 = cid.clone();
        let cert = self
            .db_read(move |conn| crate::db::nginx::get_cert_by_id(conn, &cid2))
            .ok()
            .and_then(|r| r.ok())
            .flatten()
            .ok_or_else(|| "证书不存在".to_string())?;

        // 关键：DB 里凭据是密文，构造 acme.sh 命令前必须解密成明文；
        // 写回时仍用原 cert（密文），避免把明文写回库
        let mut cert_plain = cert.clone();
        decrypt_cert_secrets(&mut cert_plain);

        crate::logic::nginx_acme::validate_for_issue(&cert_plain)?;
        let server_id = self.resolve_cert_server_id(&cert)?;
        self.ensure_ssh_connected(&server_id).await?;

        // 先探测 acme.sh，给出可操作的错误
        let acme_sh = match self.detect_acme_sh(&server_id).await? {
            ApiResponse { success: true, data: Some(p), .. } => p,
            ApiResponse { error: Some(e), .. } => return Ok(ApiResponse::err(e)),
            _ => return Ok(ApiResponse::err("未找到 acme.sh".to_string())),
        };

        let cmd = crate::logic::nginx_acme::build_issue_cmd(&cert_plain, &acme_sh)?;
        let (ok, output) = match self.run_acme_command(&server_id, &cmd).await {
            Ok(v) => v,
            Err(e) => return Ok(ApiResponse::err(e)),
        };
        if !ok {
            return Ok(ApiResponse::err(format!("证书申请失败:\n{}", output)));
        }

        // 写回确定性路径 + 签发时间（逻辑抽为纯函数，便于单测）
        let now_ts = chrono::Utc::now().timestamp();
        let (updated, pem, key) = crate::logic::nginx_acme::apply_issue_result(&cert, now_ts);

        let to_store = updated.clone();
        self.db_write(move |conn| {
            crate::db::nginx::update_nginx_cert(conn, &to_store).map_err(|e| e.to_string())
        })??;

        Ok(ApiResponse::ok(serde_json::json!({
            "success": true,
            "pem": pem,
            "key": key,
            "makeTime": now_ts,
            "output": output,
        })))
    }

    /// 续签证书：执行 `acme.sh --renew --force`，刷新签发时间。
    pub async fn renew_nginx_cert(&self, cert_id: &str) -> Result<ApiResponse<serde_json::Value>, String> {
        // 与 issue 共用同一把按证书粒度的锁（两者不可同时跑）
        let _guard = match crate::logic::nginx_acme::try_begin_issuance(cert_id) {
            Some(g) => g,
            None => {
                return Ok(ApiResponse::err(
                    "该证书有一次签发/续签正在进行中，请等待其完成后再试".to_string(),
                ))
            }
        };
        let cid = cert_id.to_string();
        let cid2 = cid.clone();
        let cert = self
            .db_read(move |conn| crate::db::nginx::get_cert_by_id(conn, &cid2))
            .ok()
            .and_then(|r| r.ok())
            .flatten()
            .ok_or_else(|| "证书不存在".to_string())?;

        if cert.cert_type != 1 {
            return Ok(ApiResponse::err("该证书不是 ACME 自动签发类型，无法续签".to_string()));
        }
        let server_id = self.resolve_cert_server_id(&cert)?;
        self.ensure_ssh_connected(&server_id).await?;

        let acme_sh = match self.detect_acme_sh(&server_id).await? {
            ApiResponse { success: true, data: Some(p), .. } => p,
            ApiResponse { error: Some(e), .. } => return Ok(ApiResponse::err(e)),
            _ => return Ok(ApiResponse::err("未找到 acme.sh".to_string())),
        };

        let cmd = crate::logic::nginx_acme::build_renew_cmd(&cert, &acme_sh)?;
        let (ok, output) = match self.run_acme_command(&server_id, &cmd).await {
            Ok(v) => v,
            Err(e) => return Ok(ApiResponse::err(e)),
        };
        if !ok {
            return Ok(ApiResponse::err(format!("证书续签失败:\n{}", output)));
        }

        let now_ts = chrono::Utc::now().timestamp();
        let updated = crate::logic::nginx_acme::apply_renew_result(&cert, now_ts);

        let to_store = updated.clone();
        self.db_write(move |conn| {
            crate::db::nginx::update_nginx_cert(conn, &to_store).map_err(|e| e.to_string())
        })??;

        Ok(ApiResponse::ok(serde_json::json!({
            "success": true,
            "makeTime": now_ts,
            "output": output,
        })))
    }

    /// 找出所有到期待续签的 ACME 证书（autoRenew 开启且签发超过 60 天）。
    /// 供定时任务调用。
    pub async fn find_certs_needing_renewal(&self) -> Vec<(String, String)> {
        let now = chrono::Utc::now().timestamp();
        let all: Vec<NginxCert> = self
            .db_read(|conn| -> Result<Vec<NginxCert>, String> {
                let mut stmt = conn
                    .prepare("SELECT * FROM nginx_certs WHERE certType = 1 AND autoRenew = 1")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map([], crate::db::nginx::row_to_nginx_cert)
                    .map_err(|e| e.to_string())?;
                Ok(rows.filter_map(|r| r.ok()).collect())
            })
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default();

        all.into_iter()
            .filter(|c| crate::logic::nginx_acme::needs_renewal(c.make_time, now))
            .map(|c| (c.id, format!("{} ({})", c.name, c.domain)))
            .collect()
    }

    // ============ 多服务器同步（一键同步）============

    /// 读取 preset 的额外同步目标
    pub async fn get_nginx_preset_targets(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<crate::db::nginx::NginxPresetTarget>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| {
            crate::db::nginx::get_preset_targets(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    /// 覆盖设置 preset 的同步目标
    pub async fn set_nginx_preset_targets(
        &self,
        preset_id: &str,
        targets: Vec<crate::db::nginx::NginxPresetTarget>,
    ) -> Result<ApiResponse<()>, String> {
        let pid = preset_id.to_string();
        self.db_write(move |conn| {
            crate::db::nginx::set_preset_targets(conn, &pid, &targets)
                .map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(()))
    }

    /// 解析「一键同步」的完整目标列表：主目标（preset.serverId）+ 额外目标，去重。
    ///
    /// 主目标排在最前，保证默认先更新原目标机；主目标为空（未绑定）时跳过。
    ///
    /// `pub`：CLI 需在真正执行前拿到**与实际部署完全相同**的目标列表来逐个做
    /// 服务器级审批检查——自行重复解析会与执行路径漂移（漏检某台即形同虚设）。
    pub fn resolve_sync_targets(
        &self,
        preset_id: &str,
    ) -> Result<Vec<(String, String)>, String> {
        let pid = preset_id.to_string();
        let (preset, extras) = self.with_db(|db| {
            let presets = crate::db::nginx::get_all_nginx_presets(db);
            let p = presets
                .data
                .unwrap_or_default()
                .into_iter()
                .find(|x| x.id == pid);
            let extras = db
                .conn()
                .prepare(
                    "SELECT serverId, configPath FROM nginx_preset_targets
                     WHERE presetId = ?1 ORDER BY sort ASC",
                )
                .and_then(|mut st| {
                    let rows = st.query_map(rusqlite::params![pid], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?;
                    Ok(rows.filter_map(|x| x.ok()).collect::<Vec<_>>())
                })
                .unwrap_or_default();
            (p, extras)
        });

        let preset = preset.ok_or_else(|| format!("preset {} 不存在", preset_id))?;

        let mut out: Vec<(String, String)> = Vec::new();
        let mut seen: Vec<String> = Vec::new();

        // 主目标优先（configPath 用 preset 自身的）
        if !preset.server_id.is_empty() {
            seen.push(preset.server_id.clone());
            out.push((preset.server_id.clone(), preset.config_path.clone()));
        }
        // 额外目标（可覆盖 configPath，空则回落到 preset 的）
        for (sid, cpath) in extras {
            if sid.is_empty() || seen.contains(&sid) {
                continue;
            }
            seen.push(sid.clone());
            let path = if cpath.is_empty() {
                preset.config_path.clone()
            } else {
                cpath
            };
            out.push((sid, path));
        }
        Ok(out)
    }

    /// 一键同步（整体配置）：把同一份配置依次部署到所有目标服务器。
    ///
    /// 顺序执行（沿用 CICD 部署的 fan-out 形态）：单台失败不中断其余目标，
    /// 每台独立返回结果，由调用方汇总展示。
    pub async fn sync_nginx_preset_to_servers(
        &self,
        preset_id: &str,
        content: &str,
        confirmed: Option<bool>,
    ) -> Result<ApiResponse<serde_json::Value>, String> {
        self.sync_nginx_preset_to_servers_ex(preset_id, content, confirmed, false)
            .await
    }

    /// `sync_nginx_preset_to_servers` 的完整版（含 `interactive` 语义）。
    pub async fn sync_nginx_preset_to_servers_ex(
        &self,
        preset_id: &str,
        content: &str,
        confirmed: Option<bool>,
        interactive: bool,
    ) -> Result<ApiResponse<serde_json::Value>, String> {
        let targets = self.resolve_sync_targets(preset_id)?;
        // 全部目标逐个过门禁：任一需审批即整体拒绝，避免「部署了一半」
        let ids: Vec<String> = targets.iter().map(|(id, _)| id.clone()).collect();
        self.ensure_nginx_write_allowed(&ids, confirmed, interactive).await?;
        if targets.is_empty() {
            return Ok(ApiResponse::err(
                "没有可同步的目标服务器（请先绑定服务器或添加同步目标）".to_string(),
            ));
        }

        let mut results = Vec::new();
        let mut ok_count = 0usize;
        for (server_id, config_path) in &targets {
            let outcome = self
                .deploy_nginx_config(server_id, config_path, content, None)
                .await;
            let entry = match outcome {
                Ok(resp) if resp.success => {
                    ok_count += 1;
                    let backup = resp
                        .data
                        .as_ref()
                        .map(|d| d.backup_path.clone())
                        .unwrap_or_default();
                    serde_json::json!({
                        "serverId": server_id,
                        "configPath": config_path,
                        "success": true,
                        "backupPath": backup,
                        "message": resp.data.map(|d| d.message).unwrap_or_default(),
                    })
                }
                Ok(resp) => serde_json::json!({
                    "serverId": server_id,
                    "configPath": config_path,
                    "success": false,
                    "message": resp.error.unwrap_or_else(|| "部署失败".to_string()),
                }),
                Err(e) => serde_json::json!({
                    "serverId": server_id,
                    "configPath": config_path,
                    "success": false,
                    "message": e,
                }),
            };
            results.push(entry);
        }

        Ok(ApiResponse::ok(serde_json::json!({
            "total": targets.len(),
            "succeeded": ok_count,
            "failed": targets.len() - ok_count,
            "results": results,
        })))
    }

    /// 一键同步（分解部署）：把主配置 + 子文件依次部署到所有目标服务器。
    pub async fn sync_nginx_preset_decomposed(
        &self,
        preset_id: &str,
        main_content: &str,
        sub_files: Vec<NginxSubFile>,
    ) -> Result<ApiResponse<serde_json::Value>, String> {
        let targets = self.resolve_sync_targets(preset_id)?;
        if targets.is_empty() {
            return Ok(ApiResponse::err(
                "没有可同步的目标服务器（请先绑定服务器或添加同步目标）".to_string(),
            ));
        }

        let mut results = Vec::new();
        let mut ok_count = 0usize;
        for (server_id, config_path) in &targets {
            // 每个目标独立克隆子文件（deploy 会消费所有权）
            let subs: Vec<NginxSubFile> = sub_files
                .iter()
                .map(|s| NginxSubFile {
                    filename: s.filename.clone(),
                    content: s.content.clone(),
                })
                .collect();
            let outcome = self
                .deploy_nginx_config_decomposed(server_id, config_path, main_content, subs)
                .await;
            let entry = match outcome {
                Ok(resp) if resp.success => {
                    ok_count += 1;
                    let backup = resp
                        .data
                        .as_ref()
                        .map(|d| d.backup_path.clone())
                        .unwrap_or_default();
                    serde_json::json!({
                        "serverId": server_id,
                        "configPath": config_path,
                        "success": true,
                        "backupPath": backup,
                        "message": resp.data.map(|d| d.message).unwrap_or_default(),
                    })
                }
                Ok(resp) => serde_json::json!({
                    "serverId": server_id,
                    "configPath": config_path,
                    "success": false,
                    "message": resp.error.unwrap_or_else(|| "部署失败".to_string()),
                }),
                Err(e) => serde_json::json!({
                    "serverId": server_id,
                    "configPath": config_path,
                    "success": false,
                    "message": e,
                }),
            };
            results.push(entry);
        }

        Ok(ApiResponse::ok(serde_json::json!({
            "total": targets.len(),
            "succeeded": ok_count,
            "failed": targets.len() - ok_count,
            "results": results,
        })))
    }

    // ============ Nginx DB Operations ============

    pub async fn get_all_nginx_presets(
        &self,
    ) -> Result<ApiResponse<Vec<crate::db::nginx::NginxPreset>>, String> {
        Ok(self.with_db(|db| crate::db::nginx::get_all_nginx_presets(db)))
    }

    pub async fn add_nginx_preset(
        &self,
        preset: crate::db::nginx::NginxPreset,
    ) -> Result<ApiResponse<crate::db::nginx::NginxPreset>, String> {
        Ok(self.with_db(|db| crate::db::nginx::add_nginx_preset(db, preset)))
    }

    pub async fn update_nginx_preset(
        &self,
        preset: crate::db::nginx::NginxPreset,
    ) -> Result<ApiResponse<()>, String> {
        Ok(self.with_db(|db| crate::db::nginx::update_nginx_preset(db, preset)))
    }

    pub async fn delete_nginx_preset(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let id = id.to_string();
        Ok(self.with_db(move |db| crate::db::nginx::delete_nginx_preset(db, &id)))
    }

    pub async fn get_nginx_config_versions(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<crate::db::nginx::NginxConfigVersion>>, String> {
        let pid = preset_id.to_string();
        Ok(self.with_db(move |db| crate::db::nginx::get_config_versions(db, &pid)))
    }

    pub async fn add_nginx_config_version(
        &self,
        version: crate::db::nginx::NginxConfigVersion,
    ) -> Result<ApiResponse<crate::db::nginx::NginxConfigVersion>, String> {
        Ok(self.with_db(|db| crate::db::nginx::add_config_version(db, version)))
    }

    pub async fn set_current_nginx_version(
        &self,
        preset_id: &str,
        version_id: &str,
    ) -> Result<ApiResponse<()>, String> {
        let pid = preset_id.to_string();
        let vid = version_id.to_string();
        Ok(self.with_db(move |db| crate::db::nginx::set_current_version(db, &pid, &vid)))
    }

    // ============ NginxServer CRUD ============

    pub async fn get_servers_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxServer>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxServer>, String> {
            crate::db::nginx::get_servers_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn get_nginx_server_by_id(
        &self,
        id: &str,
    ) -> Result<ApiResponse<Option<NginxServer>>, String> {
        let sid = id.to_string();
        let result = self.db_read(move |conn| -> Result<Option<NginxServer>, String> {
            crate::db::nginx::get_server_by_id(conn, &sid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_server(&self, server: &NginxServer) -> Result<ApiResponse<()>, String> {
        let s = server.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_server(conn, &s).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_server(
        &self,
        server: &NginxServer,
    ) -> Result<ApiResponse<()>, String> {
        let s = server.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_server(conn, &s).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_server(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let sid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_server(conn, &sid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    /// Preview a single server block config (without saving to DB).
    /// Accepts the full server object + locations array as JSON,
    /// generates the config text using the same generator logic.
    pub async fn preview_nginx_server(
        &self,
        _preset_id: &str,
        server: serde_json::Value,
        locations: serde_json::Value,
    ) -> Result<ApiResponse<String>, String> {
        let s: NginxServer = serde_json::from_value(server).map_err(|e| e.to_string())?;
        let locs: Vec<NginxLocation> =
            serde_json::from_value(locations).map_err(|e| e.to_string())?;
        let result = self.db_read(move |conn| {
            crate::logic::nginx_generator::generate_server_block_preview(conn, &s, &locs)
        })??;
        Ok(ApiResponse::ok(result))
    }

    // ============ NginxLocation CRUD ============

    pub async fn get_locations_by_server(
        &self,
        server_id: &str,
    ) -> Result<ApiResponse<Vec<NginxLocation>>, String> {
        let sid = server_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxLocation>, String> {
            crate::db::nginx::get_locations_by_server(conn, &sid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_location(
        &self,
        location: &NginxLocation,
    ) -> Result<ApiResponse<()>, String> {
        let loc = location.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_location(conn, &loc).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_location(
        &self,
        location: &NginxLocation,
    ) -> Result<ApiResponse<()>, String> {
        let loc = location.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_location(conn, &loc).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_location(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let sid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_location(conn, &sid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxUpstream CRUD ============

    pub async fn get_upstreams_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxUpstream>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxUpstream>, String> {
            crate::db::nginx::get_upstreams_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn get_upstream_by_id(
        &self,
        id: &str,
    ) -> Result<ApiResponse<Option<NginxUpstream>>, String> {
        let uid = id.to_string();
        let result = self.db_read(move |conn| -> Result<Option<NginxUpstream>, String> {
            crate::db::nginx::get_upstream_by_id(conn, &uid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_upstream(
        &self,
        upstream: &NginxUpstream,
    ) -> Result<ApiResponse<()>, String> {
        let u = upstream.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_upstream(conn, &u).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_upstream(
        &self,
        upstream: &NginxUpstream,
    ) -> Result<ApiResponse<()>, String> {
        let u = upstream.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_upstream(conn, &u).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_upstream(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let uid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_upstream(conn, &uid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxUpstreamServer CRUD ============

    pub async fn get_upstream_servers(
        &self,
        upstream_id: &str,
    ) -> Result<ApiResponse<Vec<NginxUpstreamServer>>, String> {
        let uid = upstream_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxUpstreamServer>, String> {
            crate::db::nginx::get_upstream_servers(conn, &uid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_upstream_server(
        &self,
        upstream_server: &NginxUpstreamServer,
    ) -> Result<ApiResponse<()>, String> {
        let us = upstream_server.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_upstream_server(conn, &us).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_upstream_server(
        &self,
        upstream_server: &NginxUpstreamServer,
    ) -> Result<ApiResponse<()>, String> {
        let us = upstream_server.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_upstream_server(conn, &us).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_upstream_server(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let uid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_upstream_server(conn, &uid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxHttpParam CRUD ============

    pub async fn get_http_params_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxHttpParam>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxHttpParam>, String> {
            crate::db::nginx::get_http_params_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_http_param(
        &self,
        param: &NginxHttpParam,
    ) -> Result<ApiResponse<()>, String> {
        let p = param.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_http_param(conn, &p).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_http_param(
        &self,
        param: &NginxHttpParam,
    ) -> Result<ApiResponse<()>, String> {
        let p = param.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_http_param(conn, &p).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_http_param(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let pid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_http_param(conn, &pid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxStream CRUD ============

    pub async fn get_streams_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxStream>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxStream>, String> {
            crate::db::nginx::get_streams_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_stream(&self, stream: &NginxStream) -> Result<ApiResponse<()>, String> {
        let s = stream.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_stream(conn, &s).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_stream(
        &self,
        stream: &NginxStream,
    ) -> Result<ApiResponse<()>, String> {
        let s = stream.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_stream(conn, &s).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_stream(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let sid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_stream(conn, &sid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxCert CRUD ============

    pub async fn get_certs_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxCert>>, String> {
        let pid = preset_id.to_string();
        let mut result = self.db_read(move |conn| -> Result<Vec<NginxCert>, String> {
            crate::db::nginx::get_certs_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        // 凭据在库里是密文：返回前端前解密
        // （try_decrypt_password 对明文/密文都安全，兼容历史明文数据）
        for c in result.iter_mut() {
            decrypt_cert_secrets(c);
        }
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_cert(&self, cert: &NginxCert) -> Result<ApiResponse<()>, String> {
        let mut c = cert.clone();
        // 安全铁律：DNS API 凭据落库前必须加密，否则明文写进 SQLite
        encrypt_cert_secrets(&mut c)?;
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_cert(conn, &c).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_cert(&self, cert: &NginxCert) -> Result<ApiResponse<()>, String> {
        let mut c = cert.clone();
        encrypt_cert_secrets(&mut c)?;
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_cert(conn, &c).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_cert(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let cid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_cert(conn, &cid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxTemplate CRUD ============

    pub async fn get_templates_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxTemplate>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxTemplate>, String> {
            crate::db::nginx::get_templates_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_template(
        &self,
        template: &NginxTemplate,
    ) -> Result<ApiResponse<()>, String> {
        let t = template.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_template(conn, &t).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_template(
        &self,
        template: &NginxTemplate,
    ) -> Result<ApiResponse<()>, String> {
        let t = template.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_template(conn, &t).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_template(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let tid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_template(conn, &tid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxBasicSetting CRUD (key-value) ============

    pub async fn get_basic_settings(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxBasicSetting>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxBasicSetting>, String> {
            crate::db::nginx::get_basic_settings_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_basic_setting(
        &self,
        setting: &NginxBasicSetting,
    ) -> Result<ApiResponse<()>, String> {
        let s = setting.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_basic_setting(conn, &s).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_basic_setting(
        &self,
        setting: &NginxBasicSetting,
    ) -> Result<ApiResponse<()>, String> {
        let s = setting.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_basic_setting(conn, &s).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_basic_setting(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let sid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_basic_setting(conn, &sid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn save_basic_settings(
        &self,
        preset_id: &str,
        settings: &[NginxBasicSetting],
    ) -> Result<ApiResponse<()>, String> {
        let pid = preset_id.to_string();
        let items = settings.to_vec();
        Ok(self.db_write_tx(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_basic_settings_by_preset(conn, &pid)
                .map_err(|e| e.to_string())?;
            for s in &items {
                crate::db::nginx::add_nginx_basic_setting(conn, s).map_err(|e| e.to_string())?;
            }
            Ok(())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxParam CRUD ============

    pub async fn get_params_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxParam>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxParam>, String> {
            crate::db::nginx::get_params_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_param(&self, param: &NginxParam) -> Result<ApiResponse<()>, String> {
        let p = param.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_param(conn, &p).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_param(&self, param: &NginxParam) -> Result<ApiResponse<()>, String> {
        let p = param.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_param(conn, &p).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_param(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let pid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_param(conn, &pid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxDenyAllow CRUD ============

    pub async fn get_deny_allows_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxDenyAllow>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxDenyAllow>, String> {
            crate::db::nginx::get_deny_allows_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_deny_allow(
        &self,
        deny_allow: &NginxDenyAllow,
    ) -> Result<ApiResponse<()>, String> {
        let d = deny_allow.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_deny_allow(conn, &d).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_deny_allow(
        &self,
        deny_allow: &NginxDenyAllow,
    ) -> Result<ApiResponse<()>, String> {
        let d = deny_allow.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_deny_allow(conn, &d).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_deny_allow(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let did = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_deny_allow(conn, &did).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ NginxPassword CRUD ============

    pub async fn get_passwords_by_preset(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<Vec<NginxPassword>>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| -> Result<Vec<NginxPassword>, String> {
            crate::db::nginx::get_passwords_by_preset(conn, &pid).map_err(|e| e.to_string())
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn add_nginx_password(
        &self,
        password: &NginxPassword,
    ) -> Result<ApiResponse<()>, String> {
        let pw = password.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::add_nginx_password(conn, &pw).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn update_nginx_password(
        &self,
        password: &NginxPassword,
    ) -> Result<ApiResponse<()>, String> {
        let pw = password.clone();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::update_nginx_password(conn, &pw).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    pub async fn delete_nginx_password(&self, id: &str) -> Result<ApiResponse<()>, String> {
        let pid = id.to_string();
        Ok(self.db_write(move |conn| -> Result<(), String> {
            crate::db::nginx::delete_nginx_password(conn, &pid).map_err(|e| e.to_string())
        })??)
        .map(|_| ApiResponse::ok(()))
    }

    // ============ Config Generation ============

    pub async fn generate_nginx_config(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<String>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| {
            crate::logic::nginx_generator::generate_nginx_config(conn, &pid)
        })??;
        Ok(ApiResponse::ok(result))
    }

    pub async fn generate_nginx_config_decomposed(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<NginxConfigResult>, String> {
        let pid = preset_id.to_string();
        let result = self.db_read(move |conn| {
            crate::logic::nginx_generator::generate_nginx_config_decomposed(conn, &pid)
        })??;
        Ok(ApiResponse::ok(result))
    }

    // ============ Config Import ============

    /// Parse nginx config text and import into database.
    /// Returns a summary of what was imported.
    pub async fn import_nginx_config(
        &self,
        preset_id: &str,
        config_text: &str,
    ) -> Result<ApiResponse<serde_json::Value>, String> {
        let pid = preset_id.to_string();
        let text = config_text.to_string();

        // Parse the config
        let parsed = crate::logic::nginx_parser::parse_nginx_config(&text)
            .map_err(|e| format!("解析失败: {}", e))?;

        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let summary = serde_json::json!({
            "basic_settings": parsed.basic_settings.len(),
            "http_params": parsed.http_params.len(),
            "upstreams": parsed.upstreams.len(),
            "servers": parsed.servers.len(),
            "streams": parsed.streams.len(),
        });

        // Import in a single transaction（db_write_tx 自动 BEGIN/COMMIT/ROLLBACK）
        self.db_write_tx(move |conn| -> Result<(), String> {
            // 1. Basic settings (replace all for this preset)
            crate::db::nginx::delete_basic_settings_by_preset(conn, &pid).map_err(|e| e.to_string())?;
            for bs in &parsed.basic_settings {
                let id = format!("bs_{}", uuid::Uuid::new_v4().simple());
                crate::db::nginx::add_nginx_basic_setting(conn, &NginxBasicSetting {
                    id,
                    preset_id: pid.clone(),
                    name: bs.name.clone(),
                    value: bs.value.clone(),
                    sort: 0,
                    created_at: now.clone(),
                }).map_err(|e| e.to_string())?;
            }

            // 2. HTTP params (replace all)
            // Delete existing http params for this preset
            {
                let existing = crate::db::nginx::get_http_params_by_preset(conn, &pid)
                    .map_err(|e| e.to_string())?;
                for p in &existing {
                    crate::db::nginx::delete_nginx_http_param(conn, &p.id)
                        .map_err(|e| e.to_string())?;
                }
            }
            for hp in &parsed.http_params {
                let id = format!("hp_{}", uuid::Uuid::new_v4().simple());
                crate::db::nginx::add_nginx_http_param(conn, &NginxHttpParam {
                    id,
                    preset_id: pid.clone(),
                    name: hp.name.clone(),
                    value: hp.value.clone(),
                    enabled: true,
                    sort: 0,
                    created_at: now.clone(),
                }).map_err(|e| e.to_string())?;
            }

            // 3. Delete existing entity data for this preset, then insert new
            // Must delete child rows first (locations before servers, upstream_servers before upstreams)
            // 不再用 .ok() 吞掉错误，失败则回滚整个事务
            conn.execute("DELETE FROM nginx_locations WHERE serverId IN (SELECT id FROM nginx_servers WHERE presetId = ?1)", rusqlite::params![&pid]).map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM nginx_servers WHERE presetId = ?1", rusqlite::params![&pid]).map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM nginx_upstream_servers WHERE upstreamId IN (SELECT id FROM nginx_upstreams WHERE presetId = ?1)", rusqlite::params![&pid]).map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM nginx_upstreams WHERE presetId = ?1", rusqlite::params![&pid]).map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM nginx_streams WHERE presetId = ?1", rusqlite::params![&pid]).map_err(|e| e.to_string())?;

            // 4. Upstreams + their servers (insert new)
            for up in &parsed.upstreams {
                let up_id = format!("up_{}", uuid::Uuid::new_v4().simple());
                crate::db::nginx::add_nginx_upstream(conn, &NginxUpstream {
                    id: up_id.clone(),
                    preset_id: pid.clone(),
                    name: up.name.clone(),
                    // 必须沿用 parser 判定的类型：0=HTTP、1=Stream。
                    // 原先硬编码 0，导致 `stream {}` 内的 upstream 被当作 HTTP
                    // upstream → 生成时被写进 `http {}`，而 `stream` 内的
                    // proxy_pass 仍引用它 → nginx 报
                    //   no port in upstream "xxx"
                    proxy_type: up.proxy_type,
                    strategy: up.strategy.clone(),
                    descr: up.descr.clone(),
                    param_json: if up.extra_params.is_empty() { String::new() } else { serde_json::to_string(&up.extra_params).unwrap_or_default() },
                    sort: 0,
                    // 导入的 upstream 默认不开启节点监控（避免对未授权节点探测）
                    monitor: false,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                }).map_err(|e| e.to_string())?;

                for us in &up.servers {
                    let us_id = format!("us_{}", uuid::Uuid::new_v4().simple());
                    crate::db::nginx::add_nginx_upstream_server(conn, &NginxUpstreamServer {
                        id: us_id,
                        upstream_id: up_id.clone(),
                        address: us.address.clone(),
                        port: us.port,
                        weight: us.weight,
                        max_fails: us.max_fails,
                        fail_timeout: if us.fail_timeout.is_empty() { "10s".to_string() } else { us.fail_timeout.clone() },
                        max_conns: us.max_conns,
                        backup: us.backup,
                        down: us.down,
                        sort: 0,
                        enabled: true,
                        param: us.param.clone(),
                        // 导入的节点健康状态未知，置 -1（未检测）
                        monitor_status: -1,
                        // P0-4: 保留源配置中参数是否显式出现，保证 max_fails=3 等可忠实复现
                        weight_explicit: us.weight_explicit,
                        max_fails_explicit: us.max_fails_explicit,
                        fail_timeout_explicit: us.fail_timeout_explicit,
                        max_conns_explicit: us.max_conns_explicit,
                    }).map_err(|e| e.to_string())?;
                }
            }

            // 5. Servers + locations
            // Collect unique certs from imported SSL servers, insert into nginx_certs
            let mut cert_map: Vec<(String, String, String)> = Vec::new(); // (pem|key key, pem, key)
            for srv in &parsed.servers {
                if srv.ssl != 0 && !srv.pem.is_empty() && !srv.key.is_empty() {
                    let key = format!("{}|{}", srv.pem, srv.key);
                    if !cert_map.iter().any(|(k, _, _)| k == &key) {
                        cert_map.push((key, srv.pem.clone(), srv.key.clone()));
                    }
                }
            }
            // Insert cert records — reuse imported_cert_ prefix for the original cert_id
            let mut cert_lookup: std::collections::HashMap<String, String> = std::collections::HashMap::new(); // pem|key -> cert_id
            for (idx, (pem_key, pem_path, key_path)) in cert_map.iter().enumerate() {
                let cert_id = format!("icert_{}", uuid::Uuid::new_v4().simple());
                let domain = format!("imported_{}", idx);
                crate::db::nginx::add_nginx_cert(conn, &NginxCert::manual(
                    cert_id.clone(),
                    pid.clone(),
                    format!("导入证书 #{}", idx + 1),
                    pem_path.clone(),
                    key_path.clone(),
                    domain.clone(),
                    now.clone(),
                )).map_err(|e| e.to_string())?;
                cert_lookup.insert(pem_key.clone(), cert_id);
            }

            for srv in &parsed.servers {
                let srv_id = format!("sv_{}", uuid::Uuid::new_v4().simple());
                // Resolve cert_id for imported SSL servers
                let resolved_cert_id = if srv.ssl != 0 && !srv.pem.is_empty() && !srv.key.is_empty() {
                    let key = format!("{}|{}", srv.pem, srv.key);
                    cert_lookup.get(&key).cloned().unwrap_or_else(|| srv.cert_id.clone())
                } else {
                    srv.cert_id.clone()
                };

                let _ = crate::db::nginx::add_nginx_server(conn, &NginxServer {
                    id: srv_id.clone(),
                    preset_id: pid.clone(),
                    proxy_type: srv.proxy_type,
                    listen: srv.listen.clone(),
                    ip: srv.ip.clone(),
                    def: srv.def,
                    ipv6: srv.ipv6,
                    proxy_protocol: srv.proxy_protocol,
                    server_name: srv.server_name.clone(),
                    ssl: srv.ssl != 0,
                    cert_id: resolved_cert_id,
                    pem: srv.pem.clone(),
                    key: srv.key.clone(),
                    rewrite: srv.rewrite,
                    rewrite_listen: srv.rewrite_listen.clone(),
                    http2: srv.http2,
                    protocols: srv.protocols.clone(),
                    password_id: srv.password_id.clone(),
                    deny_allow: srv.deny_allow,
                    deny_id: srv.deny_id.clone(),
                    allow_id: srv.allow_id.clone(),
                    proxy_upstream_id: srv.proxy_upstream_id.clone(),
                    descr: srv.descr.clone(),
                    enabled: true,
                    sort: 0,
                    param_json: if srv.extra_params.is_empty() { String::new() } else { serde_json::to_string(&srv.extra_params).unwrap_or_default() },
                    created_at: now.clone(),
                    updated_at: now.clone(),
                }).map_err(|e| e.to_string())?;

                for loc in &srv.locations {
                    let loc_id = format!("loc_{}", uuid::Uuid::new_v4().simple());
                    let loc_type_val: i64 = match loc.loc_type.as_str() {
                        "proxy_pass" => 0,
                        "root" => 1,
                        "upstream" => 2,
                        "blank" => 3,
                        "return" => 4,
                        // 空 loc_type（如 named location @router/@ops-coffee，只有 rewrite 无 proxy/root/return）
                        // → 映射为 blank(3)，生成器不输出 proxy_pass/root/return/proxy_redirect
                        "" => 3,
                        _ => 0,
                    };
                    crate::db::nginx::add_nginx_location(conn, &NginxLocation {
                        id: loc_id,
                        server_id: srv_id.clone(),
                        enabled: true,
                        path: loc.path.clone(),
                        loc_type: loc_type_val,
                        value: loc.value.clone(),
                        // 沿用解析结果（0=http / 1=https）。原先硬编码 0，
                        // 会把导入配置里的 `proxy_pass https://…` 静默写成
                        // http://（协议丢失），与上游同类的「导入口丢字段」缺陷。
                        upstream_type: loc.upstream_type,
                        upstream_id: loc.upstream_id.clone(),
                        upstream_path: loc.upstream_path.clone(),
                        root_path: loc.root_path.clone(),
                        root_page: String::new(),
                        root_type: String::new(),
                        header: loc.header,
                        header_host: String::new(),
                        websocket: loc.websocket,
                        cros: loc.cros,
                        return_url: loc.return_url.clone(),
                        return_path: false,
                        param_json: if loc.extra_params.is_empty() { String::new() } else { serde_json::to_string(&loc.extra_params).unwrap_or_default() },
                        sort: 0,
                        descr: loc.descr.clone(),
                        created_at: now.clone(),
                    }).map_err(|e| e.to_string())?;
                }
            }

            // 5. Streams
            // Collect unique certs from imported SSL streams, insert into nginx_certs
            let mut stream_cert_map: Vec<(String, String, String)> = Vec::new();
            for st in &parsed.streams {
                if st.ssl != 0 && !st.pem.is_empty() {
                    let key = format!("{}|{}", st.pem, st.key);
                    if !stream_cert_map.iter().any(|(k, _, _)| k == &key) {
                        stream_cert_map.push((key, st.pem.clone(), st.key.clone()));
                    }
                }
            }
            let mut stream_cert_lookup: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            for (idx, (pem_key, pem_path, key_path)) in stream_cert_map.iter().enumerate() {
                let cert_id = format!("sicert_{}", uuid::Uuid::new_v4().simple());
                crate::db::nginx::add_nginx_cert(conn, &NginxCert::manual(
                    cert_id.clone(),
                    pid.clone(),
                    format!("导入流证书 #{}", idx + 1),
                    pem_path.clone(),
                    key_path.clone(),
                    "stream".to_string(),
                    now.clone(),
                )).map_err(|e| e.to_string())?;
                stream_cert_lookup.insert(pem_key.clone(), cert_id);
            }

            for st in &parsed.streams {
                let st_id = format!("st_{}", uuid::Uuid::new_v4().simple());
                // Resolve cert_id for imported SSL streams
                let resolved_cert_id = if st.ssl != 0 && !st.pem.is_empty() {
                    let key = format!("{}|{}", st.pem, st.key);
                    stream_cert_lookup.get(&key).cloned().unwrap_or_else(|| st.cert_id.clone())
                } else {
                    st.cert_id.clone()
                };
                crate::db::nginx::add_nginx_stream(conn, &NginxStream {
                    id: st_id,
                    preset_id: pid.clone(),
                    listen: st.listen.clone(),
                    proxy_upstream_id: st.proxy_upstream_id.clone(),
                    proxy_pass: st.proxy_pass.clone(),
                    ssl: st.ssl != 0,
                    cert_id: resolved_cert_id,
                    protocol: st.protocol.clone(),
                    descr: st.descr.clone(),
                    enabled: true,
                    sort: 0,
                    param_json: String::new(),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                }).map_err(|e| e.to_string())?;
            }

            Ok(())
        })??;

        Ok(ApiResponse::ok(summary))
    }

    /// Get existing data stats for a preset (for import dedup check).
    pub async fn get_nginx_preset_stats(
        &self,
        preset_id: &str,
    ) -> Result<ApiResponse<serde_json::Value>, String> {
        let pid = preset_id.to_string();
        let stats = self.db_read(move |conn| -> Result<serde_json::Value, String> {
            let server_count = crate::db::nginx::get_servers_by_preset(conn, &pid)
                .map(|v| v.len()).unwrap_or(0);
            let upstream_count = crate::db::nginx::get_upstreams_by_preset(conn, &pid)
                .map(|v| v.len()).unwrap_or(0);
            let stream_count = crate::db::nginx::get_streams_by_preset(conn, &pid)
                .map(|v| v.len()).unwrap_or(0);
            let basic_count = crate::db::nginx::get_basic_settings_by_preset(conn, &pid)
                .map(|v| v.len()).unwrap_or(0);
            Ok(serde_json::json!({
                "hasData": server_count > 0 || upstream_count > 0 || stream_count > 0 || basic_count > 0,
                "servers": server_count,
                "upstreams": upstream_count,
                "streams": stream_count,
                "basicSettings": basic_count,
            }))
        })??;
        Ok(ApiResponse::ok(stats))
    }
}

#[cfg(test)]
mod clean_dir_tests {
    use super::validate_clean_dir;

    /// 危险路径必须全部被拒——这些归一化后会让 `''/*` 展开成 `/*`
    #[test]
    fn test_rejects_dangerous_dirs() {
        for bad in ["/", "//", "///", "", "   ", "/tmp", "/var"] {
            assert!(
                validate_clean_dir(bad).is_err(),
                "{:?} 应被拒绝（会导致 rm -rf /* 或误删系统目录）",
                bad
            );
        }
    }

    /// 核心不变量：**归一化后为空**的路径必须被拒。
    ///
    /// 这是本漏洞的根因——原实现只查「原始值是否为空」，而 `"/"` 不是空串，
    /// 却在 `trim_end_matches('/')` 之后变成空串，拼进 `rm -rf ''/*` 时
    /// shell 会把 `''/*` 展开为 `/*`（绝对路径），等于清空根目录。
    /// 本测试直接锁定「归一化后为空 → 必拒」，与其它防护层无关。
    #[test]
    fn test_rejects_paths_that_normalize_to_empty() {
        for bad in ["/", "//", "///", "////", "", "   ", " / ", " / "] {
            let normalized = bad.trim().trim_end_matches('/');
            assert!(
                normalized.is_empty(),
                "前提：{:?} 归一化后应为空（实际 {:?}）",
                bad,
                normalized
            );
            assert!(
                validate_clean_dir(bad).is_err(),
                "{:?} 归一化后为空，必须拒绝（否则 rm -rf ''/* 会展开成 /*）",
                bad
            );
        }
    }

    /// 删除路径校验：根目录/空/过浅/穿越都必须被拒
    #[test]
    fn test_validate_delete_path_rejects_dangerous() {
        for bad in ["/", "//", "///", "", "   ", "/tmp", "/var", "var/www", "../etc", "/a/../etc"] {
            assert!(
                super::validate_delete_path(bad).is_err(),
                "{:?} 应被拒绝（rm -rf 该路径会造成严重后果）",
                bad
            );
        }
    }

    /// 正常路径应通过并返回去掉尾部斜杠的形式
    #[test]
    fn test_validate_delete_path_accepts_normal() {
        assert_eq!(
            super::validate_delete_path("/var/www/site").unwrap(),
            "/var/www/site"
        );
        assert_eq!(
            super::validate_delete_path("/var/www/site/").unwrap(),
            "/var/www/site"
        );
        assert_eq!(
            super::validate_delete_path("  /home/user/data  ").unwrap(),
            "/home/user/data"
        );
    }

    /// 相对路径与穿越路径必须被拒
    #[test]
    fn test_rejects_relative_and_traversal() {
        for bad in ["var/www", "./site", "../etc/passwd", "/var/www/../../etc"] {
            assert!(validate_clean_dir(bad).is_err(), "{:?} 应被拒绝", bad);
        }
    }

    /// 正常 webroot 应通过，且返回归一化结果
    #[test]
    fn test_accepts_normal_webroot() {
        assert_eq!(validate_clean_dir("/var/www/site").unwrap(), "/var/www/site");
        assert_eq!(validate_clean_dir("/var/www/site/").unwrap(), "/var/www/site");
        assert_eq!(validate_clean_dir("  /var/www/site//  ").unwrap(), "/var/www/site");
        assert_eq!(validate_clean_dir("/home/user/public_html").unwrap(), "/home/user/public_html");
    }
}
