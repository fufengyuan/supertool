/// CI/CD 部署执行引擎
///
/// 完整部署流水线：Git同步 → 构建 → 收集产物 → SFTP上传 → 远程重启
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

/// 获取用户登录 shell 的完整环境变量，确保版本管理器工具（NVM/Homebrew/nvm-windows）可用
/// 全局缓存：整个应用生命周期只 fork 一次 zsh，后续调用直接返回缓存
static SHELL_ENV_CACHE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    // 第一步：尝试从登录 shell 获取环境变量
    #[cfg(target_os = "windows")]
    let shell_output = std::process::Command::new("cmd")
        .args(["/c", "set"])
        .output()
        .ok();
    #[cfg(not(target_os = "windows"))]
    let shell_output = std::process::Command::new("zsh")
        .args(["-l", "-c", "env"])
        .output()
        .ok();

    let mut env = HashMap::new();
    if let Some(out) = shell_output {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            #[cfg(target_os = "windows")]
            let separator = '=';
            #[cfg(not(target_os = "windows"))]
            let separator = '=';
            if let Some(pos) = line.find(separator) {
                let key = &line[..pos];
                let value = &line[pos + 1..];
                env.insert(key.to_string(), value.to_string());
            }
        }
    }

    // 第二步：确保 PATH 包含常见版本管理器路径（跨平台 fallback）
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        let current_path = env
            .get("PATH")
            .cloned()
            .or_else(|| std::env::var("PATH").ok())
            .unwrap_or_default();
        let mut extra_paths: Vec<String> = Vec::new();

        #[cfg(target_os = "macos")]
        {
            // NVM (Node Version Manager)
            let nvm_dir = format!("{}/.nvm/versions/node", home);
            if std::path::Path::new(&nvm_dir).is_dir() {
                if let Ok(entries) = std::fs::read_dir(&nvm_dir) {
                    let mut versions: Vec<_> = entries
                        .filter_map(|e| e.ok())
                        .filter(|e| e.path().is_dir())
                        .filter_map(|e| e.file_name().into_string().ok())
                        .collect();
                    versions.sort();
                    if let Some(latest) = versions.last() {
                        extra_paths.push(format!("{}/{}/bin", nvm_dir, latest));
                    }
                }
            }
            // Homebrew Apple Silicon
            extra_paths.push("/opt/homebrew/bin".to_string());
            extra_paths.push("/opt/homebrew/sbin".to_string());
        }

        #[cfg(target_os = "linux")]
        {
            // NVM Linux
            let nvm_dir = format!("{}/.nvm/versions/node", home);
            if std::path::Path::new(&nvm_dir).is_dir() {
                if let Ok(entries) = std::fs::read_dir(&nvm_dir) {
                    let mut versions: Vec<_> = entries
                        .filter_map(|e| e.ok())
                        .filter(|e| e.path().is_dir())
                        .filter_map(|e| e.file_name().into_string().ok())
                        .collect();
                    versions.sort();
                    if let Some(latest) = versions.last() {
                        extra_paths.push(format!("{}/{}/bin", nvm_dir, latest));
                    }
                }
            }
            // Linux 常见路径
            extra_paths.push("/usr/local/bin".to_string());
            extra_paths.push("/snap/bin".to_string());
        }

        #[cfg(target_os = "windows")]
        {
            // NVM Windows
            let nvm_dir = format!("{}\\nvm4w\\nodejs", home);
            if std::path::Path::new(&nvm_dir).is_dir() {
                extra_paths.push(nvm_dir);
            }
            // 也扫描 NVM 安装目录下的所有 node 版本
            let nvm_root = format!("{}\\AppData\\Roaming\\nvm", home);
            if std::path::Path::new(&nvm_root).is_dir() {
                if let Ok(entries) = std::fs::read_dir(&nvm_root) {
                    let mut versions: Vec<_> = entries
                        .filter_map(|e| e.ok())
                        .filter(|e| e.path().is_dir())
                        .filter_map(|e| e.file_name().into_string().ok())
                        .filter(|n| n.starts_with("v"))
                        .collect();
                    versions.sort();
                    if let Some(latest) = versions.last() {
                        extra_paths.push(format!("{}\\{}", nvm_root, latest));
                    }
                }
            }
        }

        // 合并原有 PATH（去重）
        let sep = if cfg!(windows) { ";" } else { ":" };
        let mut all_paths = extra_paths;
        for p in current_path.split(sep) {
            if !p.is_empty() && !all_paths.iter().any(|x| x == p) {
                all_paths.push(p.to_string());
            }
        }
        env.insert("PATH".to_string(), all_paths.join(sep));
    }
    env
});

/// 获取用户登录 shell 环境变量（从缓存读取，不重复 fork）
fn get_user_shell_env() -> &'static HashMap<String, String> {
    &SHELL_ENV_CACHE
}

/// 获取 shell 环境变量的副本（供外部模块使用，如 tauri commands 的 run_command）
pub fn get_shell_env_for_command() -> HashMap<String, String> {
    SHELL_ENV_CACHE.clone()
}

/// 创建继承用户 shell 环境变量的本地 Command（替代 Command::new）
/// 自动加载 NVM、Homebrew、nvm、rvm 等所有 shell 初始化的环境变量
pub fn user_shell_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    // 超时/drop 时杀掉子进程，避免残留进程长时间持有 .git/index.lock
    cmd.kill_on_drop(true);
    let shell_env = get_user_shell_env();
    // 注入用户 shell 的完整环境变量
    for (key, value) in shell_env {
        cmd.env(key, value);
    }
    cmd
}

/// 同步版本（用于 collect_artifacts 等非异步场景）
#[allow(dead_code)]
fn user_shell_cmd_sync(program: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    let shell_env = get_user_shell_env();
    for (key, value) in shell_env {
        cmd.env(key, value);
    }
    cmd
}

/// 阶段超时封装：超时后 Future 被 drop（kill_on_drop 会杀掉子进程释放 git 锁），
/// 返回可读错误而非无限挂起（根治「部署卡在某阶段」）
async fn with_timeout<F, T>(fut: F, secs: u64, desc: &str) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    tokio::time::timeout(std::time::Duration::from_secs(secs), fut)
        .await
        .map_err(|_| format!("{} 超时(>{}s)，已终止", desc, secs))?
}

/// 删除可能残留于共享 clone 目录的 .git/index.lock（前一个超时/中断的 git 进程留下的锁，
/// git 会死等该锁不超时 → 直接导致后续部署卡住）。只清理明显残留的锁（mtime 超过 60s），
/// 避免误删正在进行的 git 操作持有的活跃锁。
fn clean_git_index_lock(dir: &Path) {
    let lock = dir.join(".git").join("index.lock");
    if !lock.exists() {
        return;
    }
    if let Ok(meta) = lock.metadata() {
        if let Ok(modified) = meta.modified() {
            if let Ok(age) = modified.elapsed() {
                if age.as_secs() < 60 {
                    return; // 活跃锁，不删
                }
            }
        }
    }
    if let Err(e) = fs::remove_file(&lock) {
        log::warn!("[cicd] 清理 {} 失败: {}", lock.display(), e);
    }
}

/// 解析目录所在的 Git 仓库根目录；不在任何 Git 工作区内时返回 None。
///
/// 部署根目录常常是仓库的子目录（如 `SRC/mall/seller-api`），那里**没有** `.git` 是正常的，
/// 因此绝不能用 `path.join(".git").exists()` 判定是否 Git 仓库——那会让这类配置静默跳过
/// 分支切换与代码拉取，部署到的是本地旧代码。
fn git_repo_root(path: &Path) -> Option<PathBuf> {
    let out = user_shell_cmd_sync(&crate::logic::git::find_git())
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let root = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if root.is_empty() {
        return None;
    }
    Some(PathBuf::from(root))
}

// =================== Types ===================

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DeployServerConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    #[serde(rename = "privateKey")]
    pub private_key: Option<String>,
    #[serde(rename = "deployDir")]
    pub deploy_dir: String,
    #[serde(rename = "libDir")]
    pub lib_dir: Option<String>,
    pub label: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DeployModuleConfig {
    pub name: Option<String>,
    pub path: Option<String>,
    #[serde(rename = "buildPath")]
    pub build_path: Option<String>,
    #[serde(rename = "buildCommand")]
    pub build_command: Option<String>,
    #[serde(rename = "buildTool")]
    pub build_tool: Option<String>,
    #[serde(rename = "outputPath")]
    pub output_path: Option<String>,
    #[serde(rename = "artifactName")]
    pub artifact_name: Option<String>,
    #[serde(rename = "artifactType")]
    pub artifact_type: Option<String>,
    #[serde(rename = "libFilterRules")]
    pub lib_filter_rules: Option<String>,
    #[serde(rename = "deployOrder")]
    pub deploy_order: i64,
    #[serde(rename = "deployPath")]
    pub deploy_path: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DeployConfig {
    #[serde(rename = "repoUrl")]
    pub repo_url: String,
    pub branch: String,
    #[serde(rename = "localPath")]
    pub local_path: Option<String>,
    #[serde(rename = "buildTool")]
    pub build_tool: Option<String>,
    #[serde(rename = "buildCommand")]
    pub build_command: Option<String>,
    #[serde(rename = "buildPath")]
    pub build_path: Option<String>,
    #[serde(rename = "npmScript")]
    pub npm_script: Option<String>,
    #[serde(rename = "npmCustomScript")]
    pub npm_custom_script: Option<String>,
    #[serde(rename = "mavenHome")]
    pub maven_home: Option<String>,
    #[serde(rename = "javaHome")]
    pub java_home: Option<String>,
    #[serde(rename = "npmHome")]
    pub npm_home: Option<String>,
    #[serde(rename = "nodeHome")]
    pub node_home: Option<String>,
    #[serde(rename = "mavenProfile")]
    pub maven_profile: Option<String>,
    #[serde(rename = "mavenSettings")]
    pub maven_settings: Option<String>,
    pub modules: Vec<DeployModuleConfig>,
    #[serde(rename = "skipTests")]
    pub skip_tests: bool,
    #[serde(rename = "parentBuildMode")]
    pub parent_build_mode: bool,
    #[serde(rename = "parentBuildPath")]
    pub parent_build_path: Option<String>,
    pub servers: Vec<DeployServerConfig>,
    #[serde(rename = "deployDir")]
    pub deploy_dir: String,
    #[serde(rename = "libDir")]
    pub lib_dir: Option<String>,
    #[serde(rename = "restartScript")]
    pub restart_script: Option<String>,
    #[serde(rename = "libSeparate")]
    pub lib_separate: bool,
    #[serde(rename = "buildMode")]
    pub build_mode: String,
    /// 环境变量（多环境部署时注入构建进程，如 NODE_ENV=production）
    #[serde(rename = "envVars", default)]
    pub env_vars: HashMap<String, String>,
    /// 健康检查 URL（部署+重启后探活，失败自动回滚）
    #[serde(rename = "healthCheckUrl", default)]
    pub health_check_url: Option<String>,
    /// 健康检查单次超时（秒）
    #[serde(rename = "healthCheckTimeout", default = "default_health_check_timeout")]
    pub health_check_timeout: u64,
    /// 健康检查重试次数
    #[serde(rename = "healthCheckRetries", default = "default_health_check_retries")]
    pub health_check_retries: u32,
    /// 单体前端的产物输出目录（相对代码目录，如 build/h5；空则自动扫描 dist 候选）
    #[serde(rename = "outputPath", default)]
    pub output_path: Option<String>,
    /// 单体（单产物）部署的 lib 分离过滤规则（每行一个通配模式，仅打包匹配依赖；空=全部）
    #[serde(rename = "libFilterRules", default)]
    pub lib_filter_rules: Option<String>,
    /// 增量上传：对比产物 hash 只传变更文件
    #[serde(rename = "incrementalUpload", default = "default_true_fn")]
    pub incremental_upload: bool,
    /// 本次部署的环境名（日志展示用）
    #[serde(rename = "environmentName", default)]
    pub environment_name: Option<String>,
}

fn default_health_check_timeout() -> u64 {
    30
}

fn default_health_check_retries() -> u32 {
    3
}

fn default_true_fn() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Artifact {
    pub name: String,
    #[serde(rename = "localPath")]
    pub local_path: String,
    pub module: Option<String>,
    #[serde(rename = "isLib")]
    pub is_lib: bool,
    #[serde(rename = "isCompressed")]
    pub is_compressed: bool,
    #[serde(rename = "deployPath")]
    pub deploy_path: Option<String>,
}

#[derive(Debug, Clone)]
pub enum DeployEvent {
    LogLine { line: String },
    Progress { percent: f64, message: String },
    StepStart { step: String },
    StepEnd { step: String, status: String },
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProgressEvent {
    pub stage: String,
    pub status: String,
    pub message: String,
    pub progress: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DeployResult {
    #[serde(rename = "deployId")]
    pub deploy_id: String,
    pub success: bool,
    #[serde(rename = "logFilePath")]
    pub log_file_path: String,
    #[serde(rename = "artifactPaths")]
    pub artifact_paths: Vec<String>,
    pub error: Option<String>,
    pub cancelled: Option<bool>,
}

// =================== Deploy Engine ===================

pub async fn execute_deploy(
    config: &DeployConfig,
    data_dir: &str,
    deploy_id: &str,
    on_progress: impl Fn(ProgressEvent) + Send + Sync,
    is_cancelled: impl Fn() -> bool,
) -> Result<DeployResult, String> {
    let log_dir = PathBuf::from(data_dir).join("deploy-logs");
    fs::create_dir_all(&log_dir).map_err(|e| format!("创建日志目录失败: {}", e))?;
    // 顺带轮转旧日志（不阻塞：失败只记日志）
    //
    // 背景（2026-12-03 实测）：`deploy-logs` 原本**没有任何清理机制**，
    // 用户目录里堆到 137MB / 771 个文件，最早是 4 月的，`deploy_logs` 表
    // 也有 2981 条记录（10 月后只有 24 条，其余全是历史堆积）。
    // 放在部署开始时清理（而不是启动时）：这类用户只在部署时才在意它。
    rotate_deploy_logs(&log_dir, DEPLOY_LOG_KEEP_DAYS, DEPLOY_LOG_MAX_FILES);
    // 部署产物目录同理（每次部署建一个子目录，含 jar/dist 等）。
    // 单独一套更保守的限额：产物清理更敏感（可能要回滚用），只删明显过期的。
    let artifacts_root = PathBuf::from(data_dir).join("deploy-artifacts");
    rotate_deploy_artifacts(&artifacts_root, DEPLOY_ARTIFACT_KEEP_DAYS);

    let log_file = log_dir.join(format!("{}.log", deploy_id));
    let artifact_dir = PathBuf::from(data_dir)
        .join("deploy-artifacts")
        .join(deploy_id);

    let emit = |stage: &str, status: &str, msg: &str| {
        let event = ProgressEvent {
            stage: stage.to_string(),
            status: status.to_string(),
            message: msg.to_string(),
            progress: None,
        };
        // Log to file
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_file)
        {
            let _ = writeln!(
                f,
                "[{}] [{}] [{}] {}",
                chrono::Utc::now().to_rfc3339(),
                stage,
                status,
                msg
            );
        }
        on_progress(event);
    };

    // 日志明确展示代码实际目录（localPath），避免误以为在仓库根构建
    let deploy_dir_display = config
        .local_path
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&config.repo_url);
    emit(
        "deploy",
        "starting",
        &format!("开始部署 {}", deploy_dir_display),
    );

    // Step 1: Git sync or use local path
    let project_path = match with_timeout(do_git_sync(config, &emit), 300, "Git 同步").await {
        Ok(p) => p,
        Err(e) => {
            emit("deploy", "failed", &e);
            return Ok(DeployResult {
                deploy_id: deploy_id.to_string(),
                success: false,
                log_file_path: log_file.to_string_lossy().to_string(),
                artifact_paths: vec![],
                error: Some(e),
                cancelled: None,
            });
        }
    };

    emit("git", "success", "代码同步完成");

    // 检查是否已取消
    if is_cancelled() {
        emit("deploy", "cancelled", "部署已被用户取消");
        return Ok(DeployResult {
            deploy_id: deploy_id.to_string(),
            success: false,
            log_file_path: log_file.to_string_lossy().to_string(),
            artifact_paths: vec![],
            error: Some("用户取消部署".to_string()),
            cancelled: Some(true),
        });
    }

    // Step 1.5: Install dependencies (git_clone mode only)
    if is_git_clone_mode(&config.build_mode) {
        if let Err(e) = with_timeout(install_dependencies(config, &project_path, &emit), 600, "依赖安装").await {
            emit("deps", "failed", &e);
            return Ok(DeployResult {
                deploy_id: deploy_id.to_string(),
                success: false,
                log_file_path: log_file.to_string_lossy().to_string(),
                artifact_paths: vec![],
                error: Some(e),
                cancelled: None,
            });
        }
    }

    // Step 2: Build
    if let Err(e) = with_timeout(do_build(config, &project_path, &emit), 900, "构建").await {
        emit("build", "failed", &e);
        return Ok(DeployResult {
            deploy_id: deploy_id.to_string(),
            success: false,
            log_file_path: log_file.to_string_lossy().to_string(),
            artifact_paths: vec![],
            error: Some(e),
            cancelled: None,
        });
    }

    emit("build", "success", "构建完成");

    // 检查是否已取消
    if is_cancelled() {
        emit("deploy", "cancelled", "部署已被用户取消");
        return Ok(DeployResult {
            deploy_id: deploy_id.to_string(),
            success: false,
            log_file_path: log_file.to_string_lossy().to_string(),
            artifact_paths: vec![],
            error: Some("用户取消部署".to_string()),
            cancelled: Some(true),
        });
    }

    // Step 3: Collect artifacts
    let artifacts = match collect_artifacts(&project_path, config, &emit) {
        Ok(a) => a,
        Err(e) => {
            emit("collect", "failed", &e);
            return Ok(DeployResult {
                deploy_id: deploy_id.to_string(),
                success: false,
                log_file_path: log_file.to_string_lossy().to_string(),
                artifact_paths: vec![],
                error: Some(e),
                cancelled: None,
            });
        }
    };

    if artifacts.is_empty() {
        let err = "未收集到任何构建产物，请检查模块配置和产物路径".to_string();
        emit("collect", "failed", &err);
        return Ok(DeployResult {
            deploy_id: deploy_id.to_string(),
            success: false,
            log_file_path: log_file.to_string_lossy().to_string(),
            artifact_paths: vec![],
            error: Some(err),
            cancelled: None,
        });
    }

    emit(
        "collect",
        "success",
        &format!("产物收集完成 ({} 个)", artifacts.len()),
    );

    // Copy artifacts to deploy-artifacts directory
    fs::create_dir_all(&artifact_dir).map_err(|e| format!("创建产物目录失败: {}", e))?;
    let mut artifact_paths = vec![];
    for artifact in &artifacts {
        let dest = artifact_dir.join(&artifact.name);
        if let Err(e) = fs::copy(&artifact.local_path, &dest) {
            emit(
                "collect",
                "warning",
                &format!("复制 {} 失败: {}", artifact.name, e),
            );
            continue;
        }
        artifact_paths.push(dest.to_string_lossy().to_string());
    }

    // Step 4: Deploy to servers (parallel)
    if config.servers.is_empty() {
        let err = "未配置部署服务器".to_string();
        emit("ssh", "failed", &err);
        return Ok(DeployResult {
            deploy_id: deploy_id.to_string(),
            success: false,
            log_file_path: log_file.to_string_lossy().to_string(),
            artifact_paths,
            error: Some(err),
            cancelled: None,
        });
    }

    // 检查是否已取消（构建完成后、上传前）
    if is_cancelled() {
        emit("deploy", "cancelled", "部署已被用户取消");
        return Ok(DeployResult {
            deploy_id: deploy_id.to_string(),
            success: false,
            log_file_path: log_file.to_string_lossy().to_string(),
            artifact_paths,
            error: Some("用户取消部署".to_string()),
            cancelled: Some(true),
        });
    }

    let mut deploy_results = Vec::new();
    for srv in &config.servers {
        match with_timeout(deploy_to_server(srv, &artifacts, config, &emit), 600, "SSH 部署").await {
            Ok(_) => {
                let label = srv.label.as_deref().unwrap_or("服务器");
                emit(
                    "ssh",
                    "success",
                    &format!("{} ({}) 部署完成", label, srv.host),
                );
                deploy_results.push(true);
            }
            Err(e) => {
                let label = srv.label.as_deref().unwrap_or("服务器");
                emit(
                    "ssh",
                    "failed",
                    &format!("{} ({}) 部署失败: {}", label, srv.host, e),
                );
                deploy_results.push(false);
            }
        }
    }

    let failed_count = deploy_results.iter().filter(|&&r| !r).count();
    if failed_count > 0 {
        let err = format!("{} 台服务器部署失败", failed_count);
        emit("deploy", "failed", &err);
        return Ok(DeployResult {
            deploy_id: deploy_id.to_string(),
            success: false,
            log_file_path: log_file.to_string_lossy().to_string(),
            artifact_paths,
            error: Some(err),
            cancelled: None,
        });
    }

    // Step 5: Restart (if configured)
    // 前端项目（npm/pnpm/yarn）直接替换静态文件，不需要重启脚本
    let build_tool = config.build_tool.as_deref().unwrap_or("maven");
    let is_frontend = ["npm", "pnpm", "yarn"].contains(&build_tool);

    if let Some(ref script) = config.restart_script.as_ref().filter(|s| !s.is_empty()) {
        if !is_frontend {
            for srv in &config.servers {
                if let Err(e) = with_timeout(execute_restart(srv, script, &config.deploy_dir, &emit), 120, "远程重启").await {
                    emit("restart", "failed", &e);
                    // Non-fatal: restart might fail but deploy succeeded
                }
            }
        } else {
            emit(
                "restart",
                "skipped",
                "前端项目无需重启脚本，静态文件已直接替换",
            );
        }
    }

    // Step 6: 健康检查 + 失败自动回滚（配置了 healthCheckUrl 才启用）
    if let Some(ref url) = config.health_check_url.as_ref().filter(|u| !u.is_empty()) {
        let env_label = config
            .environment_name
            .as_deref()
            .unwrap_or("")
            .to_string();
        emit(
            "health",
            "checking",
            &format!(
                "健康检查{}: {}",
                if env_label.is_empty() {
                    String::new()
                } else {
                    format!("（{}）", env_label)
                },
                url
            ),
        );
        if let Err(e) = health_check(url, config.health_check_timeout, config.health_check_retries, &emit).await {
            emit("health", "failed", &format!("健康检查未通过: {}，开始自动回滚...", e));
            let mut rollback_errors: Vec<String> = vec![];
            for srv in &config.servers {
                if let Err(re) = rollback_server(srv, config, &emit).await {
                    rollback_errors.push(format!("{}: {}", srv.host, re));
                }
            }
            let err = if rollback_errors.is_empty() {
                "健康检查失败，已自动回滚到上一版本".to_string()
            } else {
                format!(
                    "健康检查失败，回滚部分失败（需人工处理）: {}",
                    rollback_errors.join("; ")
                )
            };
            emit("deploy", "failed", &err);
            return Ok(DeployResult {
                deploy_id: deploy_id.to_string(),
                success: false,
                log_file_path: log_file.to_string_lossy().to_string(),
                artifact_paths,
                error: Some(err),
                cancelled: None,
            });
        }
        emit("health", "success", "健康检查通过");
    }

    emit("deploy", "complete", "部署成功完成");

    Ok(DeployResult {
        deploy_id: deploy_id.to_string(),
        success: true,
        log_file_path: log_file.to_string_lossy().to_string(),
        artifact_paths,
        error: None,
        cancelled: None,
    })
}

// =================== Git Sync ===================

/// 统一去掉 Git 远程引用前缀：`remotes/origin/x` / `origin/x` → 短分支名 `x`。
/// UI 分支下拉也要做同一归一化，避免 `git pull origin remotes/origin/x` 找不到远程引用。
pub(crate) fn strip_branch_remote_prefix(raw: &str) -> &str {
    raw.strip_prefix("remotes/origin/")
        .or_else(|| raw.strip_prefix("origin/"))
        .unwrap_or(raw)
}

async fn do_git_sync(
    config: &DeployConfig,
    emit: &impl Fn(&str, &str, &str),
) -> Result<PathBuf, String> {
    // Determine working directory based on build mode
    // 只有显式 git_clone 才克隆；single/maven/空串等历史值一律按本地目录（默认本地）
    if !is_git_clone_mode(&config.build_mode) {
        // ★ 用户显式选择「本地目录构建」时绝不能静默回退成克隆。
        // 原来的兜底是「local 模式但没有 local_path → 走下面的克隆分支」，于是
        // 「我选了本地」和「实际在 cicd-workspace 构建」同时成立 —— 开关看着有用其实无效。
        // （build_deploy_config 已把 localPath 回退成 gitRepo.path，正常路径不会空；
        //  真为空说明是 CLI/MCP 直接构造的 DeployConfig —— 这种更要报错，不能偷偷克隆。）
        let local_path = config
            .local_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if local_path.is_none() {
            return Err(
                "构建方式为「本地目录构建」，但没有本地代码目录（localPath）。\
                 请到配置页「项目与分支」步骤填写/选择代码目录，\
                 或把构建方式改成「独立工作区构建」。"
                    .to_string(),
            );
        }
        // Local mode: use local project directory（上面已保证非空）
        {
            let local_path = local_path.expect("上面已校验非 None");
            emit("git", "info", &format!("本地目录构建（不复制代码）：{}", local_path));
            let path = PathBuf::from(local_path);
            if !path.exists() {
                return Err(format!("本地路径不存在: {}", local_path));
            }

            // 判定是否在 Git 工作区内（部署根可能是仓库子目录，那里没有 .git 目录）
            let Some(repo_root) = git_repo_root(&path) else {
                emit(
                    "git",
                    "warning",
                    &format!("使用本地目录: {} (不在 Git 工作区内，跳过分支切换)", local_path),
                );
                return Ok(path);
            };
            if repo_root != path {
                emit(
                    "git",
                    "info",
                    &format!("Git 仓库根目录: {}（部署目录为其子目录）", repo_root.display()),
                );
            }

            // Fetch and pull
            emit("git", "pulling", "拉取最新代码...");

            let output = user_shell_cmd(&crate::logic::git::find_git())
                .args(["fetch", "origin"])
                .current_dir(&path)
                .output()
                .await
                .map_err(|e| format!("git fetch 失败: {}", e))?;

            if !output.status.success() {
                let err = String::from_utf8_lossy(&output.stderr);
                return Err(format!("git fetch 失败: {}", err.trim()));
            }

            // Checkout branch（对齐 Electron 原版逻辑）
            let raw_branch = if config.branch.is_empty() {
                "main"
            } else {
                &config.branch
            };
            // 剥离 remotes/origin/ 与 origin/ 前缀，避免 git pull 双重前缀或远程引用错误
            let branch = strip_branch_remote_prefix(raw_branch);
            let output = user_shell_cmd(&crate::logic::git::find_git())
                .args(["checkout", branch])
                .current_dir(&path)
                .output()
                .await
                .map_err(|e| format!("git checkout 失败: {}", e))?;

            if !output.status.success() {
                // 分支不存在，从 origin 创建
                let output2 = user_shell_cmd(&crate::logic::git::find_git())
                    .args(["checkout", "-b", branch, &format!("origin/{}", branch)])
                    .current_dir(&path)
                    .output()
                    .await
                    .map_err(|e| format!("git checkout -b 失败: {}", e))?;

                if !output2.status.success() {
                    let err = String::from_utf8_lossy(&output2.stderr);
                    return Err(format!("git checkout 失败: {}", err.trim()));
                }
            }

            // Pull latest - 本地模式智能合并（不强制要求提交）
            // 先检查是否有未提交改动
            let status_output = user_shell_cmd(&crate::logic::git::find_git())
                .args(["status", "--porcelain"])
                .current_dir(&path)
                .output()
                .await
                .map_err(|e| format!("git status 失败: {}", e))?;

            let has_changes = !status_output.stdout.is_empty();

            if has_changes {
                // 有未提交改动，先 stash
                emit("git", "info", "检测到未提交改动，暂存后拉取...");

                let stash_output = user_shell_cmd(&crate::logic::git::find_git())
                    .args(["stash", "push", "-m", "supertool-auto-stash"])
                    .current_dir(&path)
                    .output()
                    .await
                    .map_err(|e| format!("git stash 失败: {}", e))?;

                if !stash_output.status.success() {
                    let err = String::from_utf8_lossy(&stash_output.stderr);
                    // stash 失败可能是因为没有实际改动（如空文件），继续尝试 pull
                    emit("git", "warning", &format!("stash 跳过: {}", err.trim()));
                }
            }

            // 执行 pull（使用 --rebase 确保线性合并）
            let pull_output = user_shell_cmd(&crate::logic::git::find_git())
                .args(["pull", "--rebase", "origin", branch])
                .current_dir(&path)
                .output()
                .await
                .map_err(|e| format!("git pull 失败: {}", e))?;

            let mut pull_failure: Option<String> = None;
            if !pull_output.status.success() {
                let err = String::from_utf8_lossy(&pull_output.stderr);
                // 先恢复 stash，再把 pull 失败作为部署失败上报——不能把旧代码部署成功后记 success。
                emit("git", "warning", &format!("pull 失败: {}", err.trim()));
                pull_failure = Some(format!("git pull 失败: {}", err.trim()));
            }

            // 如果之前有改动，恢复 stash
            if has_changes {
                let pop_output = user_shell_cmd(&crate::logic::git::find_git())
                    .args(["stash", "pop"])
                    .current_dir(&path)
                    .output()
                    .await;

                match pop_output {
                    Ok(o) if o.status.success() => {
                        emit("git", "info", "已恢复本地改动");
                    }
                    Ok(o) => {
                        let err = String::from_utf8_lossy(&o.stderr);
                        // stash pop 有冲突，给警告但不阻塞构建
                        emit(
                            "git",
                            "warning",
                            &format!("恢复改动有冲突，请手动处理: {}", err.trim()),
                        );
                    }
                    Err(e) => {
                        emit("git", "warning", &format!("stash pop 失败: {}", e));
                    }
                }
            }

            if let Some(err) = pull_failure {
                return Err(err);
            }
            emit(
                "git",
                "success",
                &format!("使用本地目录: {} (已同步 {})", local_path, branch),
            );
            return Ok(path);
        }
    }

    // Clone from remote (git_clone mode or fallback)
    let repo_url = &config.repo_url;
    let repo_name = get_repo_name(repo_url);
    let workspace = crate::logic::data_dir::cicd_workspace_dir();
    fs::create_dir_all(&workspace).map_err(|e| format!("创建工作目录失败: {}", e))?;

    let target = workspace.join(&repo_name);
    // 显式打出工作区位置：这就是「不要走 cicd-workspace」时用户想确认/关掉的那条路径，
    // 日志里必须能一眼看到实际用的是工作区还是本机目录（见 git 步骤的前后两条 emit）
    emit(
        "git",
        "info",
        &format!("独立工作区构建：{}", target.display()),
    );

    if target.exists() {
        emit("git", "pulling", "拉取最新代码...");

        // 清理共享工作目录的残留 git 锁，避免后续命令死等 index.lock
        clean_git_index_lock(&target);

        // 剥离 origin/ 前缀，避免 git pull origin origin/xxx 双重前缀
        let raw_branch = if config.branch.is_empty() {
            "main"
        } else {
            &config.branch
        };
        let branch = strip_branch_remote_prefix(raw_branch);

        // Fetch latest
        let fetch_output = user_shell_cmd(&crate::logic::git::find_git())
            .args(["fetch", "origin"])
            .current_dir(&target)
            .output()
            .await
            .map_err(|e| format!("git fetch 失败: {}", e))?;

        if !fetch_output.status.success() {
            let err = String::from_utf8_lossy(&fetch_output.stderr);
            return Err(format!("git fetch 失败: {}", err.trim()));
        }

        // Checkout branch
        let checkout_output = user_shell_cmd(&crate::logic::git::find_git())
            .args(["checkout", branch])
            .current_dir(&target)
            .output()
            .await
            .map_err(|e| format!("git checkout 失败: {}", e))?;

        if !checkout_output.status.success() {
            // 分支不存在本地，尝试从 origin 创建
            let checkout_output2 = user_shell_cmd(&crate::logic::git::find_git())
                .args(["checkout", "-b", branch, &format!("origin/{}", branch)])
                .current_dir(&target)
                .output()
                .await
                .map_err(|e| format!("git checkout -b 失败: {}", e))?;

            if !checkout_output2.status.success() {
                let err = String::from_utf8_lossy(&checkout_output2.stderr);
                return Err(format!("git checkout 失败: {}", err.trim()));
            }
        }

        // Pull with rebase to ensure linear history and proper merge
        // 如果 rebase 失败，尝试 reset --hard 强制同步到远程
        let pull_output = user_shell_cmd(&crate::logic::git::find_git())
            .args(["pull", "--rebase", "origin", branch])
            .current_dir(&target)
            .output()
            .await
            .map_err(|e| format!("git pull 失败: {}", e))?;

        if !pull_output.status.success() {
            let err = String::from_utf8_lossy(&pull_output.stderr);
            emit(
                "git",
                "warning",
                &format!("rebase 失败，尝试硬重置: {}", err.trim()),
            );

            // 尝试硬重置到远程分支（丢弃本地改动）
            let reset_output = user_shell_cmd(&crate::logic::git::find_git())
                .args(["reset", "--hard", &format!("origin/{}", branch)])
                .current_dir(&target)
                .output()
                .await
                .map_err(|e| format!("git reset 失败: {}", e))?;

            if !reset_output.status.success() {
                let err2 = String::from_utf8_lossy(&reset_output.stderr);
                return Err(format!(
                    "git reset --hard 失败: {}（请检查分支是否存在）",
                    err2.trim()
                ));
            }

            emit(
                "git",
                "success",
                &format!("代码已强制同步 (分支: {})", branch),
            );
        } else {
            emit("git", "success", &format!("代码已更新 (分支: {})", branch));
        }
    } else {
        emit("git", "cloning", &format!("克隆仓库 {}", repo_url));

        let clone_branch = strip_branch_remote_prefix(if config.branch.is_empty() { "main" } else { &config.branch });
        let output = Command::new(crate::logic::git::find_git())
            .args(["clone", "-b", clone_branch, repo_url])
            .current_dir(&workspace)
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| format!("git clone 失败: {}", e))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(format!("git clone 失败: {}", err.trim()));
        }

        emit("git", "success", "仓库已克隆");
    }

    Ok(target)
}

/// 是否「克隆到独立工作区」模式。
///
/// 历史判据是 `build_mode == "local"` 才走本地目录，**其余全部克隆** —— 于是库里
/// `single`（助手默认）/ `maven`（core add_cicd_config 默认）/ 空串这些历史值
/// 都会不知不觉走进 `cicd-workspace`，而配置页上又没有对应开关（见 buildMode.ts 注释）。
/// 现在反过来判定：**只有显式 git_clone 才克隆**，语义最保守，也和老数据兼容。
pub(crate) fn is_git_clone_mode(build_mode: &str) -> bool {
    build_mode.trim() == "git_clone"
}

fn get_repo_name(url: &str) -> String {
    let name = url
        .split('/')
        .last()
        .unwrap_or("repo")
        .trim_end_matches(".git");
    name.to_string()
}

// =================== Dependencies ===================

/// git_clone 模式依赖更新检测：比较顶层 lock 文件与 node_modules 内安装状态副本的 mtime。
/// - npm:  `package-lock.json`      vs `node_modules/.package-lock.json`
/// - pnpm: `pnpm-lock.yaml`         vs `node_modules/.pnpm/lock.yaml`
/// - yarn: `yarn.lock`              vs `node_modules/.yarn-integrity`
/// 顶层 lock 比安装副本新 → 仓库依赖定义已更新（git pull 刚拉下），node_modules 还是旧依赖
/// → 需要重装（否则打包报错）。install 会更新安装副本 mtime，之后自然跳过。
/// 无 lock 文件时退回 package.json 与 node_modules 的 mtime 比较；仍拿不到则保守视为需要安装。
fn deps_need_update(install_path: &Path) -> bool {
    let node_modules = install_path.join("node_modules");
    let pairs: [(&str, &str); 3] = [
        ("package-lock.json", ".package-lock.json"),
        ("pnpm-lock.yaml", ".pnpm/lock.yaml"),
        ("yarn.lock", ".yarn-integrity"),
    ];
    for (lock_name, state_rel) in pairs {
        let lock = install_path.join(lock_name);
        if !lock.exists() {
            continue;
        }
        let state = node_modules.join(state_rel);
        if !state.exists() {
            // 安装副本不存在（如 yarn berry 不生成 .yarn-integrity），退回与 node_modules 目录 mtime 比较
            let lock_m = lock.metadata().ok().and_then(|m| m.modified().ok());
            let nm_m = node_modules.metadata().ok().and_then(|m| m.modified().ok());
            match (lock_m, nm_m) {
                (Some(l), Some(n)) => return l > n,
                _ => return true,
            }
        }
        // 低精度文件系统下 lock 与安装副本同秒时 l > s 为 false 会漏装一次，概率极低且下轮自愈
        let lock_m = lock.metadata().ok().and_then(|m| m.modified().ok());
        let state_m = state.metadata().ok().and_then(|m| m.modified().ok());
        match (lock_m, state_m) {
            (Some(l), Some(s)) => return l > s,
            _ => return true,
        }
    }
    // 无 lock 文件：package.json 比 node_modules 新 → 需要装
    let pkg = install_path.join("package.json");
    if pkg.exists() {
        let pkg_m = pkg.metadata().ok().and_then(|m| m.modified().ok());
        let nm_m = node_modules.metadata().ok().and_then(|m| m.modified().ok());
        match (pkg_m, nm_m) {
            (Some(p), Some(n)) => return p > n,
            _ => return true,
        }
    }
    false
}

/// Install dependencies for git_clone mode (npm/pnpm/yarn install)
/// 仅在 node_modules 缺失/空，或依赖定义有更新（lock 文件变化）时执行
async fn install_dependencies(
    config: &DeployConfig,
    project_path: &PathBuf,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    // For multi-module projects, check root first, then module paths
    // Determine where to install dependencies:
    // 1. Root project path (if has package.json)
    // 2. Module build paths (if root doesn't have package.json but modules do)

    // First check root project path
    let root_package_json = project_path.join("package.json");
    let install_paths: Vec<PathBuf> = if root_package_json.exists() {
        // Monorepo style: package.json at root
        vec![project_path.clone()]
    } else if !config.modules.is_empty() {
        // Multi-module non-monorepo: each module may have its own package.json
        config
            .modules
            .iter()
            .filter_map(|m| {
                let module_path = if let Some(ref bp) = m.build_path {
                    project_path.join(bp)
                } else if let Some(ref p) = m.path {
                    project_path.join(p)
                } else {
                    return None;
                };
                if module_path.join("package.json").exists() {
                    Some(module_path)
                } else {
                    None
                }
            })
            .collect()
    } else {
        // Single project with build_path
        let build_path = if let Some(ref bp) = config.build_path {
            project_path.join(bp)
        } else {
            project_path.clone()
        };
        if build_path.join("package.json").exists() {
            vec![build_path]
        } else {
            vec![]
        }
    };

    if install_paths.is_empty() {
        emit("deps", "skipped", "非前端项目，跳过依赖安装");
        return Ok(());
    }

    // Install dependencies for each path
    for install_path in &install_paths {
        // Check if node_modules exists and is non-empty
        let node_modules = install_path.join("node_modules");
        let node_modules_nonempty = if node_modules.exists() {
            match fs::read_dir(&node_modules) {
                Ok(entries) => entries.count() > 0,
                Err(_) => false,
            }
        } else {
            false
        };
        // node_modules 已存在且非空时，检测依赖是否有更新（lock 文件变化），有才重装
        let needs_install = if node_modules_nonempty {
            deps_need_update(install_path)
        } else {
            true
        };

        if !needs_install {
            let path_name = if install_path == project_path {
                "根目录"
            } else {
                install_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("module")
            };
            emit(
                "deps",
                "skipped",
                &format!("{} 依赖无更新，跳过安装", path_name),
            );
            continue;
        }

        // Determine install tool from build_tool config (use first module's build_tool if available)
        let tool = config
            .modules
            .first()
            .and_then(|m| m.build_tool.as_deref())
            .or(config.build_tool.as_deref())
            .unwrap_or("npm");

        let install_cmd = match tool {
            "pnpm" => "pnpm install",
            "yarn" => "yarn",
            _ => "npm install",
        };

        let path_name = if install_path == project_path {
            "根目录"
        } else {
            install_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("module")
        };
        emit(
            "deps",
            "installing",
            &format!("{} 安装依赖: {}", path_name, install_cmd),
        );

        let mut cmd = user_shell_cmd("sh");
        cmd.arg("-c")
            .arg(install_cmd)
            .current_dir(install_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        // Inject NODE_HOME and npm paths
        if let Some(ref node_home) = config.node_home {
            cmd.env("NODE_HOME", node_home);
        }
        extend_path_npm(&mut cmd, &config.node_home, &config.npm_home);
        apply_env_vars(&mut cmd, config);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("依赖安装启动失败: {}", e))?;

        let stdout = child.stdout.take().ok_or("无法获取 stdout")?;
        let stderr = child.stderr.take().ok_or("无法获取 stderr")?;

        // Stream output
        let stdout_fut = async {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            while reader
                .read_line(&mut line)
                .await
                .map(|n| n > 0)
                .unwrap_or(false)
            {
                let trimmed = line.trim_end();
                if !trimmed.is_empty() {
                    emit("deps", "installing", trimmed);
                }
                line.clear();
            }
        };
        let stderr_fut = async {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            while reader
                .read_line(&mut line)
                .await
                .map(|n| n > 0)
                .unwrap_or(false)
            {
                let trimmed = line.trim_end();
                if !trimmed.is_empty() {
                    emit("deps", "installing", trimmed);
                }
                line.clear();
            }
        };
        let status_fut = child.wait();
        let (_, _, status) = tokio::join!(stdout_fut, stderr_fut, status_fut);
        let status = status.map_err(|e| format!("等待安装进程失败: {}", e))?;

        if !status.success() {
            return Err(format!(
                "{} 依赖安装失败 (exit {})",
                path_name,
                status.code().unwrap_or(-1)
            ));
        }

        emit("deps", "success", &format!("{} 依赖安装完成", path_name));
    }

    Ok(())
}

// =================== Build ===================

/// 单体/单产物部署：解析实际构建与产物收集的根目录。
/// 优先级：parentBuildPath（单体部署选定的主模块目录，主模块常在子目录）
///         → buildPath → 项目根目录。
/// 旧实现只用 build_path（默认空 → 根目录），导致主模块在子目录时构建/收集都在根目录，
/// 拿不到 jar。此处把两种路径统一到同一解析规则，保证「在哪构建、就在哪收集」。
fn single_deploy_root(config: &DeployConfig, project_path: &Path) -> PathBuf {
    if let Some(pbp) = config.parent_build_path.as_deref().filter(|s| !s.is_empty()) {
        project_path.join(pbp)
    } else if let Some(bp) = config.build_path.as_deref().filter(|s| !s.is_empty()) {
        project_path.join(bp)
    } else {
        project_path.to_path_buf()
    }
}

/// `single_deploy_root` 的克隆模式版本：绝对路径视为「相对仓库根」，与
/// `resolve_against_clone_root` 同一套改写规则，避免 join 语义把构建根整体替换掉。
fn single_deploy_root_checked(config: &DeployConfig, project_path: &Path) -> PathBuf {
    let root = single_deploy_root(config, project_path);
    if is_git_clone_mode(&config.build_mode) {
        return resolve_against_clone_root(&root, project_path, "--");
    }
    root
}

/// 克隆模式下把路径对齐到工作区根。
///
/// 为什么需要：`parentBuildPath` / 模块行 `modulePath` 允许绝对路径，而存量 git_clone
/// 配置里确实存在写死的 `/Users/otherdev/projects/.../SRC/mall`（本机源码目录）。
/// `Path::join` 遇绝对路径会**整体替换前缀**，于是构建跑在**本机源码目录**里 ——
/// 用户以为在用隔离工作区，实际污染了本机工作副本（反之亦然）。
/// 这里把绝对路径折叠成「相对工作区根」的候选，再按「存在性」挑：
/// 完整尾部 → 末段（兼容 localPath 曾为子目录的老数据）→ 原样（仅用于报错信息）。
fn resolve_against_clone_root(
    path: &Path,
    clone_root: &Path,
    label: &str,
) -> PathBuf {
    if !path.is_absolute() {
        return clone_root.join(path);
    }
    // 1) 从最长尾部开始找：优先保留 worktree 内部结构（如 SRC/front/mall-h5）
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();
    for start in 0..parts.len().saturating_sub(1) {
        let rel = parts[start..].join("/");
        let candidate = clone_root.join(&rel);
        if candidate.exists() {
            return candidate;
        }
    }
    // 2) 末段回退（localPath 曾为子目录时，历史模块行常带仓库前缀）
    if let Some(last) = path.file_name() {
        let candidate = clone_root.join(last);
        if candidate.exists() {
            return candidate;
        }
    }
    // 3) 都不存在：原始信息交给调用方报错，绝不再拿绝对路径去构建本机目录
    clone_root.join(label)
}

/// 在项目目录下查找前端构建产物目录（dist）。
/// 候选顺序：显式 dist 目录（dist / dist/build/h5 等 uni-app 布局）→ package.json 的
/// vite/outDir 配置。找不到返回 None。
fn find_dist_dir(project_root: &Path) -> Option<PathBuf> {
    const CANDIDATES: [&str; 5] = [
        "dist",
        "dist/build/h5",
        "build/dist",
        "unpackage/dist/build/h5",
        "build",
    ];
    for c in CANDIDATES {
        let p = project_root.join(c);
        if p.is_dir() {
            return Some(p);
        }
    }
    // 从 package.json 读 vite outDir
    let pkg = project_root.join("package.json");
    if let Ok(content) = fs::read_to_string(&pkg) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
            if let Some(out_dir) = v
                .get("build")
                .and_then(|b| b.get("outDir"))
                .and_then(|o| o.as_str())
            {
                let p = project_root.join(out_dir);
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// 收集前端 dist 目录为单个 zip 产物。
/// zip 内保留相对路径结构；产物名取主模块目录名。
fn emit_collect_dist(
    dist_dir: &Path,
    config: &DeployConfig,
    artifacts: &mut Vec<Artifact>,
) -> Result<(), String> {
    let root_name = dist_dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "dist".to_string());
    let zip_name = format!("{}.zip", root_name);
    let tmp_base = std::env::temp_dir()
        .join(format!("supertool-artifacts-{}", std::process::id()));
    fs::create_dir_all(&tmp_base).map_err(|e| format!("创建临时目录失败: {}", e))?;
    let zip_path = tmp_base.join(&zip_name);

    // zip -r 对已存在的档案是追加而非重建，必须先删旧包，
    // 否则同进程二次构建会把上次已删除文件的陈旧条目留在包内
    match fs::remove_file(&zip_path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("删除旧产物包失败: {}", e)),
    }

    create_zip(dist_dir, &zip_path, None, false)
        .map_err(|e| format!("压缩 dist 目录失败: {}", e))?;

    artifacts.push(Artifact {
        name: zip_name.clone(),
        local_path: zip_path.to_string_lossy().to_string(),
        // module 带上主模块目录全路径标识，避免不同项目同名 dist 产物混淆
        module: single_deploy_module_label(config),
        is_lib: false,
        is_compressed: true,
        deploy_path: Some(config.deploy_dir.clone()),
    });
    Ok(())
}

/// 单体部署的模块标识：优先 parentBuildPath/buildPath（相对路径），否则项目根目录名。
/// 用于产物 module 字段区分「同名 dist 目录、不同项目」的场景。
fn single_deploy_module_label(config: &DeployConfig) -> Option<String> {
    config
        .parent_build_path
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| config.build_path.as_deref().filter(|s| !s.is_empty()))
        .map(|s| s.to_string())
}

async fn do_build(
    config: &DeployConfig,
    project_path: &PathBuf,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    let has_modules = !config.modules.is_empty();

    if has_modules && config.parent_build_mode && config.build_tool.as_deref() == Some("maven") {
        // Parent unified build — delegate to run_maven_build for streaming output
        emit(
            "maven",
            "starting",
            "父模块统一构建 (Maven multi-module)...",
        );

        // 聚合根：parentBuildPath join 结果需真实存在，否则回退到 localPath（聚合根）
        // 避免 parentBuildPath 与 localPath 指向同目录时 join 出双重前缀
        let parent_cwd = match config.parent_build_path.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(pbp) => {
                let joined = project_path.join(pbp);
                if joined.exists() {
                    joined
                } else {
                    project_path.clone()
                }
            }
            None => project_path.clone(),
        };

        run_maven_build(&parent_cwd, config, emit).await?;

        emit(
            "maven",
            "success",
            &format!("父模块构建成功 ({} 个子模块)", config.modules.len()),
        );
    } else if has_modules && !config.parent_build_mode {
        // 多模块部署：maven 模块在聚合根统一构建。
        // 逐模块独立 `mvn clean package` 时兄弟模块依赖无法从本地仓库解析
        // （framework 等纯依赖模块未 install，consumer 编译找不到这类包）；
        // 改为聚合根一次性 reactor 构建后所有子模块产物均生成。
        // 前端（npm/pnpm/yarn）等模块仍逐模块独立构建（各子应用构建命令不同）。
        let mut sorted_modules = config.modules.clone();
        sorted_modules.sort_by_key(|m| m.deploy_order);
        let enabled_modules: Vec<_> = sorted_modules
            .iter()
            .filter(|m| m.enabled)
            .collect();

        let maven_modules: Vec<_> = enabled_modules
            .iter()
            .filter(|m| is_maven_module(m, config))
            .cloned()
            .collect();
        if !maven_modules.is_empty() {
            emit(
                "maven",
                "starting",
                "多模块 Maven 统一构建（聚合根 reactor）...",
            );
            // 聚合根：优先配置的 parentBuildPath（相对 localPath，join 结果需真实存在），
            // 否则直接用 localPath（含聚合 pom）。多模块模式下 parentBuildPath 可能是
            // 单体模式残留（如 "SRC/mall"），与已指向聚合根的 localPath join 会产生双重前缀。
            let parent_cwd = match config
                .parent_build_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                Some(pbp) => {
                    let joined = project_path.join(pbp);
                    // join 目标不存在则回退聚合根目录本身（与 resolve_module_dir 回退策略一致）
                    if joined.exists() {
                        joined
                    } else {
                        project_path.clone()
                    }
                }
                None => project_path.clone(),
            };
            run_maven_build(&parent_cwd, config, emit).await?;
            emit(
                "maven",
                "success",
                &format!("多模块 Maven 构建成功 ({} 个 maven 模块)", maven_modules.len()),
            );
        }

        for module in &enabled_modules {
            // maven 模块已统一构建，跳过逐模块构建
            if is_maven_module(module, config) {
                continue;
            }
            if let Err(e) = build_single_module(project_path, module, config, emit).await {
                return Err(format!(
                    "模块 {} 构建失败: {}",
                    module.name.as_deref().unwrap_or("unknown"),
                    e
                ));
            }
        }
    } else {
        // Single project build（单体部署：主模块目录为准，次选 buildPath）
        // 克隆模式：绝对路径（存量配置里常见）必须折回工作区，绝不能落到本机源码目录
        let build_path = single_deploy_root_checked(config, project_path);

        let build_tool = config
            .build_tool
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| {
                // 未显式指定时按已配置的工具路径推断，最后兜底 npm
                if config.maven_home.as_deref().filter(|h| !h.trim().is_empty()).is_some() {
                    "maven"
                } else {
                    "npm"
                }
            });

        match build_tool {
            "maven" => run_maven_build(&build_path, config, emit).await?,
            "npm" | "pnpm" | "yarn" => {
                run_npm_build(&build_path, config, build_tool, emit).await?
            }
            "gradle" => run_gradle_build(&build_path, emit).await?,
            "cargo" => run_cargo_build(&build_path, config, emit).await?,
            other => {
                return Err(format!(
                    "不支持的构建工具「{}」。请在「构建配置」步骤选择构建工具",
                    other
                ))
            }
        }
    }

    Ok(())
}

/// 是否为 maven 模块：模块行显式 build_tool=maven，或继承全局构建工具且全局为 maven。
/// 用于决定多模块部署时：maven 模块统一在聚合根构建，前端等模块仍逐模块构建。
/// 注意 `Some("")`（前端"继承全局"的落库形态）必须视为未指定。
fn is_maven_module(module: &DeployModuleConfig, config: &DeployConfig) -> bool {
    let module_tool = module.build_tool.as_deref().filter(|t| !t.trim().is_empty());
    match module_tool {
        Some(t) => t == "maven",
        None => config
            .build_tool
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            == Some("maven"),
    }
}

/// 克隆模式下先折回工作区根，再走 `resolve_module_dir` 的存在性回退。
/// 模块行 modulePath 同样允许绝对路径（历史数据里真有本机源码绝对路径），
/// 不折叠会绕过工作区直接构建本机目录。
fn resolve_module_dir_checked(
    project_path: &Path,
    rel: Option<&str>,
    build_mode: &str,
) -> PathBuf {
    let rel = rel.filter(|s| !s.trim().is_empty());
    if !is_git_clone_mode(build_mode) {
        return resolve_module_dir(project_path, rel);
    }
    let Some(rel) = rel else {
        return project_path.to_path_buf();
    };
    let folded = resolve_against_clone_root(Path::new(rel), project_path, rel);
    if folded.exists() {
        return folded;
    }
    resolve_module_dir(project_path, Some(rel))
}

/// 模块目录解析：相对路径 join 项目根后不存在时，尝试剥掉与历史仓库根重叠的前缀
/// （取路径末段再 join）。用于兼容「localPath 后来从仓库根改为子目录」的存量模块行。
fn resolve_module_dir(project_path: &Path, rel: Option<&str>) -> PathBuf {
    let Some(rel) = rel.filter(|s| !s.trim().is_empty()) else {
        return project_path.to_path_buf();
    };
    let joined = project_path.join(rel);
    if joined.exists() {
        return joined;
    }
    // 末段回退：SRC/mall/base-api → base-api
    if let Some(last) = Path::new(rel).file_name() {
        let fallback = project_path.join(last);
        if fallback.exists() {
            return fallback;
        }
    }
    joined
}

async fn build_single_module(
    project_path: &PathBuf,
    module: &DeployModuleConfig,
    config: &DeployConfig,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    let raw_rel = module
        .path
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| module.build_path.clone().filter(|s| !s.is_empty()));
    // 模块行路径是当年 localPath=仓库根时扫出的相对路径（如 "SRC/mall/base-api"）；
    // 若 localPath 后来改为子目录（如 .../SRC/mall），直接 join 会双重前缀导致目录不存在。
    // 回退策略：join 不存在 → 只取相对路径末段（"base-api"）再 join。
    // 优先 modulePath（模块目录本身）而非 buildPath（可能是父目录，如 SRC/mall）。
    let build_path = resolve_module_dir_checked(
        project_path,
        raw_rel.as_deref(),
        &config.build_mode,
    );

    // Custom build command (stream output for real-time logs)
    if let Some(ref cmd) = module.build_command.as_ref().filter(|s| !s.is_empty()) {
        let final_cmd = if cmd.contains("mvn") && config.skip_tests && !cmd.contains("skipTests") {
            let appended = format!("{} -DskipTests", cmd);
            emit(
                "build",
                "info",
                &format!("已追加 -DskipTests（原始命令中未含）"),
            );
            appended
        } else {
            cmd.to_string()
        };
        emit("build", "starting", &format!("执行构建命令: {}", final_cmd));

        let mut child_cmd = user_shell_cmd("sh");
        child_cmd
            .arg("-c")
            .arg(&final_cmd)
            .current_dir(&build_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        // 注入配置的工具路径，确保自定义命令能找到 mvn/npm/node
        // 只在命令包含 mvn 时设置 JAVA_HOME，避免前端项目污染
        // 有效性校验同 run_maven_build：无效值（如 macOS stub 目录 /usr）会让 mvn 死循环
        if cmd.contains("mvn") {
            if let Some(ref java_home) = config.java_home {
                let jh = java_home.trim();
                if !jh.is_empty() && is_valid_java_home(jh) {
                    emit("build", "info", &format!("JAVA_HOME: {}", jh));
                    child_cmd.env("JAVA_HOME", jh);
                } else if !jh.is_empty() {
                    emit(
                        "build",
                        "warn",
                        &format!(
                            "JAVA_HOME 无效（{}）：目录下没有 bin/java，已跳过注入，改用系统 PATH 中的 Java",
                            jh
                        ),
                    );
                }
            }
        }
        extend_path(&mut child_cmd, &config.java_home, &config.maven_home);
        extend_path_npm(&mut child_cmd, &config.node_home, &config.npm_home);

        let mut child = child_cmd
            .spawn()
            .map_err(|e| format!("构建命令启动失败: {}", e))?;

        let stdout = child.stdout.take().ok_or("无法获取 stdout")?;
        let stderr = child.stderr.take().ok_or("无法获取 stderr")?;

        let stdout_fut = async {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            while reader
                .read_line(&mut line)
                .await
                .map(|n| n > 0)
                .unwrap_or(false)
            {
                let trimmed = line.trim_end();
                if !trimmed.is_empty() {
                    emit("build", "building", trimmed);
                }
                line.clear();
            }
        };
        let stderr_fut = async {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            while reader
                .read_line(&mut line)
                .await
                .map(|n| n > 0)
                .unwrap_or(false)
            {
                let trimmed = line.trim_end();
                if !trimmed.is_empty() {
                    emit("build", "building", trimmed);
                }
                line.clear();
            }
        };
        let status_fut = child.wait();
        let (_, _, status) = tokio::join!(stdout_fut, stderr_fut, status_fut);
        let status = status.map_err(|e| format!("等待进程失败: {}", e))?;

        if !status.success() {
            return Err(format!("构建失败 (exit {})", status.code().unwrap_or(-1)));
        }
        emit("build", "success", "构建完成");
        return Ok(());
    }

    // 模块级 build_tool 为空串时必须回退到配置级：前端提交的是 `m.buildTool || ''`，
    // 即"继承全局"会落库成 Some("")。若直接用 .or() 会因 Some("") 是"有值"而不回退，
    // 最终 tool="" 命中默认分支报「不支持的构建工具: 」（冒号后为空，极难排查）。
    let tool = module
        .build_tool
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| config.build_tool.as_deref().filter(|t| !t.trim().is_empty()))
        .unwrap_or("npm");

    match tool {
        "maven" => run_maven_build(&build_path, config, emit).await,
        "npm" | "pnpm" | "yarn" => run_npm_build(&build_path, config, tool, emit).await,
        "cargo" => run_cargo_build(&build_path, config, emit).await,
        other => Err(format!(
            "不支持的构建工具「{}」（模块 {}）。请检查该模块的构建工具配置，或确认配置级构建工具已设置",
            other,
            module.name.as_deref().unwrap_or("未命名")
        )),
    }
}

/// 将环境变量注入构建命令（多环境部署时生效，如 NODE_ENV / VITE_API_BASE）
fn apply_env_vars(cmd: &mut Command, config: &DeployConfig) {
    for (key, value) in &config.env_vars {
        if !key.is_empty() {
            cmd.env(key, value);
        }
    }
}

async fn run_maven_build(
    build_path: &Path,
    config: &DeployConfig,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    emit("maven", "starting", "开始 Maven 构建");
    let mvn = resolve_mvn_bin(&config.maven_home);

    let mut args = vec!["clean", "package"];
    if config.skip_tests {
        args.push("-DskipTests");
    }
    if let Some(profile) = config.maven_profile.as_deref().filter(|p| !p.trim().is_empty()) {
        args.push("-P");
        args.push(profile);
    }
    if let Some(ref settings) = config.maven_settings {
        if !settings.is_empty() {
            args.push("-s");
            args.push(settings);
        }
    }

    // 稳定构建：覆盖项目级 .mvn/maven.config 的并行与 Maven Build Cache 扩展。
    // 二者同时启用（如 mall 这类多模块项目 `-T 1C` + `-Dmaven.build.cache.*`）在多线程写本地仓库时
    // 会触发 "Could not acquire lock(s)"（缓存扩展与并行构建锁竞争，IDE 手动构建不踩）。
    // CICD 部署求稳求一次成功，追加 CLI 参数（优先级高于 maven.config）强制串行并禁用缓存。
    args.push("-T");
    args.push("1");
    args.push("-Dmaven.build.cache.enabled=false");

    let mut cmd = user_shell_cmd(&mvn.to_string_lossy());
    cmd.args(&args).current_dir(build_path);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    // JAVA_HOME 注入前必须校验有效性：历史上有配置被自动检测填成了 `/usr`
    // （macOS `which java` 命中 Apple stub /usr/bin/java，剥壳剥成 /usr）。
    // 该 stub 自带 JAVA_HOME 转发语义，注入后会去 exec `/usr/bin/java` 自身 →
    // 无限递归，构建挂死且无任何输出。此处兜底：无效就不注入，让 mvn 走
    // 用户登录 shell 的 PATH/JAVA_HOME（extend_path 已保证 PATH 优先）。
    match config.java_home.as_deref().filter(|h| !h.trim().is_empty()) {
        Some(jh) if is_valid_java_home(jh) => {
            cmd.env("JAVA_HOME", jh);
        }
        Some(jh) => {
            emit(
                "maven",
                "warn",
                &format!(
                    "JAVA_HOME 无效（{}）：目录下没有 bin/java，已跳过注入，改用系统 PATH 中的 Java。请在构建配置中修正 JDK 路径",
                    jh
                ),
            );
        }
        None => {}
    }
    extend_path(&mut cmd, &config.java_home, &config.maven_home);
    apply_env_vars(&mut cmd, config);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Maven 构建启动失败: {}", e))?;

    let stdout = child.stdout.take().ok_or("无法获取 Maven stdout")?;
    let stderr = child.stderr.take().ok_or("无法获取 Maven stderr")?;

    // Stream stdout + stderr concurrently
    let stdout_fut = async {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                emit("maven", "building", trimmed);
            }
            line.clear();
        }
    };
    let stderr_fut = async {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                emit("maven", "building", trimmed);
            }
            line.clear();
        }
    };
    let status_fut = child.wait();
    let (_, _, status) = tokio::join!(stdout_fut, stderr_fut, status_fut);
    let status = status.map_err(|e| format!("等待 Maven 进程失败: {}", e))?;

    if !status.success() {
        return Err(format!(
            "Maven 构建失败 (exit {})",
            status.code().unwrap_or(-1)
        ));
    }

    emit("maven", "success", "构建成功");
    Ok(())
}

async fn run_npm_build(
    build_path: &Path,
    config: &DeployConfig,
    tool: &str,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    // 命令归一：单体部署的构建命令统一走 npmScript/npmCustomScript（配置级）。
    // 存量配置的脚本曾存在首个启用模块行的 buildCommand 里（如 "npm run build:h5:staging"），
    // 此处兼容读取并回填到配置级字段，模块行命令不再是权威来源。
    // 模块行命令回退仅用于「逐模块构建」场景（parentBuildMode=false）：单体/父统一模式下
    // 模块行可能是复制后端配置的残留（如前端配置里带着 "mvn clean package" 的 mall-server 模块行），
    // 拾取其 buildCommand 会把 npm 脚本解析成 "mvn" 直接报错。
    let mut custom = config.npm_custom_script.clone();
    if !config.parent_build_mode
        && custom.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true)
    {
        if let Some(m) = config.modules.iter().find(|m| m.enabled) {
            if let Some(cmd) = m.build_command.as_deref() {
                let cmd = cmd.trim();
                // 模块行存的是完整命令（"npm run xxx" / "pnpm xxx --mode test"），
                // 剥掉包管理器前缀并截掉尾部参数，取脚本名
                let script = cmd
                    .strip_prefix("npm run ")
                    .or_else(|| cmd.strip_prefix("npx "))
                    .or_else(|| cmd.strip_prefix("pnpm run "))
                    .or_else(|| cmd.strip_prefix("pnpm "))
                    .or_else(|| cmd.strip_prefix("yarn "))
                    .or_else(|| cmd.strip_prefix("npm "))
                    .unwrap_or(cmd)
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                if !script.is_empty() && script != "build" {
                    emit(
                        "npm",
                        "info",
                        &format!("构建脚本继承自模块行: {} → {}", cmd, script),
                    );
                    custom = Some(script.to_string());
                }
            }
        }
    }
    let script = custom
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(config.npm_script.as_deref())
        .unwrap_or("build");

    // 构建前置校验：package.json 缺脚本时直接报可操作错误，而不是等 npm 报
    // "Missing script" 后 exit 1（用户只能看到无上下文的原始输出）
    let pkg_path = build_path.join("package.json");
    let mut available_scripts: Vec<String> = Vec::new();
    if pkg_path.exists() {
        if let Ok(content) = fs::read_to_string(&pkg_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(scripts) = v.get("scripts").and_then(|s| s.as_object()) {
                    available_scripts = scripts.keys().cloned().collect();
                    if !available_scripts.iter().any(|s| s == script) {
                        // 只提示 build 类候选，避免列表过长
                        let mut candidates: Vec<&String> =
                            available_scripts.iter().filter(|s| s.starts_with("build")).collect();
                        if candidates.is_empty() {
                            candidates = available_scripts.iter().collect();
                        }
                        let hint = candidates
                            .iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join("、");
                        return Err(format!(
                            "{} 脚本 \"{}\" 在 package.json 中不存在（构建目录: {}）。可用脚本: {}；请在部署配置的「构建脚本」中选择正确脚本",
                            tool, script, build_path.display(), hint
                        ));
                    }
                }
            }
        } else {
            emit(
                "npm",
                "warning",
                &format!("无法读取 {}，跳过脚本预检", pkg_path.display()),
            );
        }
    } else {
        return Err(format!(
            "构建目录 {} 下没有 package.json，请检查部署配置的「代码目录/主模块」设置（前端项目构建目录应指向含 package.json 的位置，产物输出目录请填在「产物目录」）",
            build_path.display()
        ));
    }

    emit(
        "npm",
        "starting",
        &format!(
            "开始 {} {} 构建（目录: {}{}）",
            tool,
            script,
            build_path.display(),
            if available_scripts.is_empty() {
                String::new()
            } else {
                format!(
                    ", 共 {} 个 scripts",
                    available_scripts.len()
                )
            }
        ),
    );

    let npm_cmd = resolve_npm_cmd(config, tool);

    let mut cmd = user_shell_cmd(&npm_cmd);
    cmd.args(["run", script]).current_dir(build_path);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    if let Some(ref node_home) = config.node_home {
        cmd.env("NODE_HOME", node_home);
    }
    extend_path_npm(&mut cmd, &config.node_home, &config.npm_home);
    apply_env_vars(&mut cmd, config);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{} 构建启动失败: {}", tool, e))?;

    let stdout = child.stdout.take().ok_or("无法获取 stdout")?;
    let stderr = child.stderr.take().ok_or("无法获取 stderr")?;

    // Stream stdout + stderr concurrently
    let stdout_fut = async {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                emit("npm", "building", trimmed);
            }
            line.clear();
        }
    };
    let stderr_fut = async {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                emit("npm", "building", trimmed);
            }
            line.clear();
        }
    };
    let status_fut = child.wait();
    let (_, _, status) = tokio::join!(stdout_fut, stderr_fut, status_fut);
    let status = status.map_err(|e| format!("等待 {} 进程失败: {}", tool, e))?;

    if !status.success() {
        return Err(format!(
            "{} 构建失败 (exit {})",
            tool,
            status.code().unwrap_or(-1)
        ));
    }

    emit("npm", "success", &format!("{} 构建成功", tool));
    Ok(())
}

async fn run_gradle_build(
    build_path: &Path,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    emit("gradle", "starting", "开始 Gradle 构建");

    let gradle = if build_path.join("gradlew").exists() {
        "./gradlew".to_string()
    } else {
        "gradle".to_string()
    };

    let mut cmd = user_shell_cmd("sh");
    cmd.arg("-c").arg(format!("{} clean build", gradle));
    cmd.current_dir(build_path);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Gradle 构建启动失败: {}", e))?;

    let stdout = child.stdout.take().ok_or("无法获取 Gradle stdout")?;
    let stderr = child.stderr.take().ok_or("无法获取 Gradle stderr")?;

    // Stream stdout + stderr concurrently（对齐 Maven/npm 的实时日志模式）
    let stdout_fut = async {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                emit("gradle", "building", trimmed);
            }
            line.clear();
        }
    };
    let stderr_fut = async {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                emit("gradle", "building", trimmed);
            }
            line.clear();
        }
    };
    let status_fut = child.wait();
    let (_, _, status) = tokio::join!(stdout_fut, stderr_fut, status_fut);
    let status = status.map_err(|e| format!("等待 Gradle 进程失败: {}", e))?;

    if !status.success() {
        return Err(format!(
            "Gradle 构建失败 (exit {})",
            status.code().unwrap_or(-1)
        ));
    }

    emit("gradle", "success", "Gradle 构建成功");
    Ok(())
}

fn resolve_npm_cmd(config: &DeployConfig, tool: &str) -> String {
    // 1. 优先用 npm_home（如果填的是 npm 目录或 npm 可执行文件路径）
    if let Some(ref npm_home) = config.npm_home {
        if !npm_home.is_empty() {
            let npm_path = PathBuf::from(npm_home);
            if npm_path.is_dir() {
                let bin_tool = npm_path.join("bin").join(tool);
                if bin_tool.exists() {
                    return bin_tool.to_string_lossy().to_string();
                }
            }
            // 如果填的是完整路径（如 .../bin/npm），直接用
            if npm_path.is_file() || npm_path.exists() {
                return npm_home.clone();
            }
        }
    }
    // 2. Fallback 到 node_home（如果填的是 Node 版本目录，npm 就在 bin/ 下）
    if let Some(ref node_home) = config.node_home {
        if !node_home.is_empty() {
            let node_path = PathBuf::from(node_home);
            if node_path.is_dir() {
                let bin_tool = node_path.join("bin").join(tool);
                if bin_tool.exists() {
                    return bin_tool.to_string_lossy().to_string();
                }
            }
        }
    }
    // 3. 实在没有配置，回退到系统 PATH 里的命令
    tool.to_string()
}

/// 该路径是否可作为 JAVA_HOME 注入子进程。
/// 判据与检测侧统一（含 macOS Apple stub 目录排除），见 `cicd_tools::is_valid_java_home`。
fn is_valid_java_home(home: &str) -> bool {
    crate::logic::cicd_tools::is_valid_java_home(home)
}

/// Resolve the Maven binary: if maven_home is a file (e.g., /opt/homebrew/bin/mvn),
/// use it directly; if it's a directory, append /bin/mvn.
fn resolve_mvn_bin(maven_home: &Option<String>) -> PathBuf {
    if let Some(home) = maven_home {
        let path = PathBuf::from(home);
        if path.is_file() {
            return path;
        }
        let bin = path.join("bin").join("mvn");
        if bin.exists() {
            return bin;
        }
    }
    PathBuf::from("mvn")
}

fn extend_path(cmd: &mut Command, java_home: &Option<String>, maven_home: &Option<String>) {
    let mut extra_paths = Vec::new();
    if let Some(jh) = java_home {
        extra_paths.push(format!("{}/bin", jh));
    }
    if let Some(mh) = maven_home {
        let p = PathBuf::from(mh);
        if p.is_file() {
            // maven_home 指向二进制文件如 /opt/homebrew/bin/mvn，加其父目录
            if let Some(parent) = p.parent() {
                extra_paths.push(parent.to_string_lossy().to_string());
            }
        } else {
            // maven_home 指向安装目录如 /opt/apache-maven-3.9，加 bin 子目录
            extra_paths.push(format!("{}/bin", mh));
        }
    }
    extra_paths.push("/usr/local/bin".to_string());
    extra_paths.push("/usr/bin".to_string());
    extra_paths.push("/bin".to_string());

    // 优先从用户登录 shell 获取 PATH（含 sdkman/nvm 等），而非 Tauri 进程的 PATH
    let shell_env = get_user_shell_env();
    let current_path = shell_env
        .get("PATH")
        .cloned()
        .or_else(|| std::env::var("PATH").ok())
        .unwrap_or_default();
    extra_paths.push(current_path);

    cmd.env("PATH", extra_paths.join(":"));
}

fn extend_path_npm(cmd: &mut Command, node_home: &Option<String>, npm_home: &Option<String>) {
    let mut extra_paths = Vec::new();
    if let Some(nh) = node_home {
        let p = PathBuf::from(nh);
        if p.is_file() {
            if let Some(parent) = p.parent() {
                extra_paths.push(parent.to_string_lossy().to_string());
            }
        } else {
            extra_paths.push(format!("{}/bin", nh));
        }
    }
    if let Some(nh) = npm_home {
        let npm_path = PathBuf::from(nh);
        if npm_path.is_dir() {
            extra_paths.push(format!("{}/bin", nh));
        }
    }
    extra_paths.push("/usr/local/bin".to_string());
    extra_paths.push("/usr/bin".to_string());
    extra_paths.push("/bin".to_string());

    // 优先从用户登录 shell 获取 PATH（含 sdkman/nvm 等），而非 Tauri 进程的 PATH
    let shell_env = get_user_shell_env();
    let current_path = shell_env
        .get("PATH")
        .cloned()
        .or_else(|| std::env::var("PATH").ok())
        .unwrap_or_default();
    extra_paths.push(current_path);

    cmd.env("PATH", extra_paths.join(":"));
}

// =================== Cargo Build ===================

async fn run_cargo_build(
    build_path: &Path,
    config: &DeployConfig,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    // Use custom build command if provided, otherwise default
    // If build_command contains "cargo", treat it as a full command
    // If build_command is "debug", use "cargo build"
    // Otherwise default to "cargo build --release"
    let cmd_str = config.build_command.as_deref().unwrap_or("");
    let cargo_cmd = if cmd_str.contains("cargo") {
        cmd_str.to_string()
    } else if cmd_str == "debug" {
        "cargo build".to_string()
    } else {
        "cargo build --release".to_string()
    };

    emit(
        "cargo",
        "starting",
        &format!("开始 Cargo 构建 ({})", cargo_cmd),
    );

    let mut cmd = user_shell_cmd("sh");
    cmd.arg("-c").arg(&cargo_cmd);
    cmd.current_dir(build_path);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Cargo 构建启动失败: {}", e))?;

    let stdout = child.stdout.take().ok_or("无法获取 Cargo stdout")?;
    let stderr = child.stderr.take().ok_or("无法获取 Cargo stderr")?;

    let stdout_fut = async {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                emit("cargo", "building", trimmed);
            }
            line.clear();
        }
    };
    let stderr_fut = async {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                emit("cargo", "building", trimmed);
            }
            line.clear();
        }
    };
    let status_fut = child.wait();
    let (_, _, status) = tokio::join!(stdout_fut, stderr_fut, status_fut);
    let status = status.map_err(|e| format!("等待 Cargo 进程失败: {}", e))?;

    if !status.success() {
        return Err(format!(
            "Cargo 构建失败 (exit {})",
            status.code().unwrap_or(-1)
        ));
    }

    emit("cargo", "success", "Cargo 构建成功");
    Ok(())
}

#[allow(dead_code)]
fn get_last_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let start = if lines.len() > n { lines.len() - n } else { 0 };
    lines[start..].join("\\n")
}

// =================== Artifact Collection ===================

/// 模块远程部署路径解析：模块 deployPath 是相对全局目录的**增量子路径**，
/// 拼接到全局部署目录后（如全局 /home/nginxWebUI/ui + 模块 pre-corp → /home/nginxWebUI/ui/pre-corp）。
/// 若已填绝对路径（/ 或 ~ 开头）则原样使用（兼容老配置）。
fn module_deploy_path(config: &DeployConfig, module: &DeployModuleConfig) -> String {
    match module.deploy_path.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(p) if p.starts_with('/') || p.starts_with("~/") || p == "~" => p.trim().to_string(),
        Some(p) => {
            let base = config.deploy_dir.trim_end_matches('/');
            format!("{}/{}", base, p.trim().trim_start_matches('/'))
        }
        None => config.deploy_dir.clone(),
    }
}

fn collect_artifacts(
    project_path: &PathBuf,
    config: &DeployConfig,
    emit: &impl Fn(&str, &str, &str),
) -> Result<Vec<Artifact>, String> {
    let mut artifacts = Vec::new();

    if config.modules.is_empty() || config.parent_build_mode {
        // 单产物部署（单体部署，或父统一构建的多模块）：构建根 = single_deploy_root。
        // 产物收集按工具类型分流：
        //   cargo → target/release 可执行文件
        //   maven → target 目录下的 jar（父统一构建时产物在子模块 target，如 mall-server/target，
        //           且聚合根构建不能把 parentBuildPath 指到子模块——否则 CI-Friendly `revision`
        //           不解析、兄弟依赖无法从 reactor 解析 → 必须在聚合根构建、从 outputPath 收集）
        //   npm/pnpm/yarn → 前端产物目录（zip 整目录，outputPath 如 build/h5 优先，否则自动扫描 dist）
        let is_cargo = config.build_tool.as_deref() == Some("cargo");
        let is_maven = matches!(config.build_tool.as_deref(), Some("maven"));
        // 与 do_build 用同一解析函数：必须「在哪构建、就在哪收集」，
        // 克隆模式下两边都要折回工作区根
        let root = single_deploy_root_checked(config, project_path);
        // 配置级 outputPath：相对构建根的产物子目录（maven 如 mall-server/target；前端如 build/h5）
        let configured_output = config
            .output_path
            .as_deref()
            .filter(|s| !s.trim().is_empty());

        if is_cargo {
            let out = configured_output
                .map(|p| root.join(p))
                .unwrap_or_else(|| root.join("target/release"));
            if out.exists() {
                collect_cargo_binaries(&out, &config.deploy_dir, &mut artifacts)?;
            }
        } else if is_maven {
            let out = configured_output
                .map(|p| root.join(p))
                .unwrap_or_else(|| root.join("target"));
            if out.exists() {
                collect_from_dir(
                    &out,
                    None,
                    &config.deploy_dir,
                    config.lib_separate,
                    config.lib_filter_rules.as_deref(),
                    &mut artifacts,
                )?;
            }
        } else {
            // 前端单体：产物目录优先取配置级 outputPath（dist 级目录），否则自动扫描常见 dist 候选。
            // 配置的 outputPath 目录不存在时必须给出明确警告（否则用户以为配置生效、实际打包了错误的目录）
            let dist_dir = match configured_output {
                Some(p) => {
                    let joined = root.join(p);
                    if joined.is_dir() {
                        Some(joined)
                    } else {
                        emit(
                            "collect",
                            "warning",
                            &format!(
                                "配置的产物目录 {} 不存在，已回退自动扫描（请检查项目实际输出目录）",
                                joined.display()
                            ),
                        );
                        find_dist_dir(&root)
                    }
                }
                None => find_dist_dir(&root),
            };
            if let Some(dist_dir) = dist_dir {
                emit(
                    "collect",
                    "info",
                    &format!("收集前端产物目录: {}", dist_dir.display()),
                );
                emit_collect_dist(&dist_dir, config, &mut artifacts)?;
            }
        }
    } else {
        // Multi-module
        for module in &config.modules {
            if !module.enabled {
                continue;
            }

            // 模块目录解析带存在性回退（与 build_single_module 一致，防双重前缀）
            let artifact_root = resolve_module_dir_checked(
                project_path,
                module.path.as_deref().filter(|s| !s.is_empty()).or(module.build_path.as_deref().filter(|s| !s.is_empty())),
                &config.build_mode,
            );
            // 前端模块判定：模块级或配置级 build_tool 为 npm/pnpm/yarn，或产物类型标为 dist
            let is_frontend = matches!(module.build_tool.as_deref(), Some("npm" | "pnpm" | "yarn"))
                || module.artifact_type.as_deref() == Some("dist")
                || (module.build_tool.is_none()
                    && matches!(config.build_tool.as_deref(), Some("npm" | "pnpm" | "yarn")));
            let mut output_dir = if let Some(ref op) = module.output_path {
                artifact_root.join(op)
            } else {
                artifact_root.join("target")
            };

            if !output_dir.exists() {
                // 前端模块：未填产物子目录（或该目录未生成）时回退自动扫描 dist 候选，
                // 与单体部署行为一致，避免"构建成功但静默无产物上传"
                if is_frontend {
                    match find_dist_dir(&artifact_root) {
                        Some(d) => output_dir = d,
                        None => continue,
                    }
                } else {
                    continue;
                }
            }

            // Specific artifact name (non-empty)
            if let Some(ref an) = module.artifact_name {
                if !an.is_empty() {
                    let artifact_path = output_dir.join(an);
                    if artifact_path.exists() {
                        artifacts.push(Artifact {
                            name: an.clone(),
                            local_path: artifact_path.to_string_lossy().to_string(),
                            module: module.name.clone(),
                            is_lib: false,
                            is_compressed: false,
                            deploy_path: Some(module_deploy_path(config, module)),
                        });
                    }
                    // Collect lib/ directory if lib_separate is enabled
                    if config.lib_separate {
                        let lib_dir = output_dir.join("lib");
                        if lib_dir.exists() && lib_dir.is_dir() {
                            let lib_name =
                                format!("{}-lib.zip", module.name.as_deref().unwrap_or("main"));
                            let lib_zip = output_dir.join(&lib_name);
                            if !lib_zip.exists() {
                                create_zip(
                                    &lib_dir,
                                    &lib_zip,
                                    module.lib_filter_rules.as_deref(),
                                    true,
                                )
                                .map_err(|e| format!("压缩 lib 目录失败: {}", e))?;
                            }
                            artifacts.push(Artifact {
                                name: lib_name,
                                local_path: lib_zip.to_string_lossy().to_string(),
                                module: module.name.clone(),
                                is_lib: true,
                                is_compressed: true,
                                deploy_path: Some(module_deploy_path(config, module)),
                            });
                        }
                    }
                    continue;
                }
            }

            // Handle by artifact type
            let at = module.artifact_type.as_deref().unwrap_or("");
            if at == "dist" {
                let zip_name = format!("{}.zip", module.name.as_deref().unwrap_or("dist"));
                let zip_path = output_dir.join(&zip_name);
                if !zip_path.exists() {
                    create_zip(&output_dir, &zip_path, None, false)
                        .map_err(|e| format!("压缩产物目录失败: {}", e))?;
                }
                artifacts.push(Artifact {
                    name: zip_name,
                    local_path: zip_path.to_string_lossy().to_string(),
                    module: module.name.clone(),
                    is_lib: false,
                    is_compressed: true,
                    deploy_path: Some(module_deploy_path(config, module)),
                });
                continue;
            }

            collect_from_dir(
                &output_dir,
                module.name.as_deref(),
                module_deploy_path(config, module).as_str(),
                config.lib_separate,
                module.lib_filter_rules.as_deref(),
                &mut artifacts,
            )?;
        }
    }

    Ok(artifacts)
}

fn collect_from_dir(
    output_dir: &Path,
    module: Option<&str>,
    default_deploy_path: &str,
    lib_separate: bool,
    lib_filter: Option<&str>,
    artifacts: &mut Vec<Artifact>,
) -> Result<(), String> {
    // Find .jar files
    let entries = fs::read_dir(output_dir).map_err(|e| format!("读取产物目录失败: {}", e))?;

    for entry in entries {
        let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let name = entry.file_name().to_string_lossy().to_string();

        // Skip sources/javadoc jars
        if name.contains("-sources") || name.contains("-javadoc") {
            continue;
        }

        if name.ends_with(".jar") {
            artifacts.push(Artifact {
                name: name.clone(),
                local_path: path.to_string_lossy().to_string(),
                module: module.map(|s| s.to_string()),
                is_lib: false,
                is_compressed: false,
                deploy_path: Some(default_deploy_path.to_string()),
            });
        }
    }

    // Collect lib/ if libSeparate is enabled
    if lib_separate {
        let lib_dir = output_dir.join("lib");
        if lib_dir.exists() && lib_dir.is_dir() {
            let zip_name = format!("{}-lib.zip", module.unwrap_or("main"));
            let zip_path = output_dir.join(&zip_name);

            // Create zip of lib directory (skip if already exists)
            if !zip_path.exists() {
                create_zip(&lib_dir, &zip_path, lib_filter, true)
                    .map_err(|e| format!("压缩 lib 目录失败: {}", e))?;
            }

            artifacts.push(Artifact {
                name: zip_name,
                local_path: zip_path.to_string_lossy().to_string(),
                module: module.map(|s| s.to_string()),
                is_lib: true,
                is_compressed: true,
                deploy_path: Some(default_deploy_path.to_string()),
            });
        }
    }

    Ok(())
}

/// Collect Cargo binary artifacts from `target/release/`.
/// Finds executable files (no extension) at the top level,
/// excluding well-known Cargo build artifacts.
fn collect_cargo_binaries(
    output_dir: &Path,
    default_deploy_path: &str,
    artifacts: &mut Vec<Artifact>,
) -> Result<(), String> {
    let entries = fs::read_dir(output_dir).map_err(|e| format!("读取产物目录失败: {}", e))?;

    for entry in entries {
        let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let name = entry.file_name().to_string_lossy().to_string();

        // Skip known Cargo build artifacts
        if name.ends_with(".d")
            || name.ends_with(".rlib")
            || name.ends_with(".rmeta")
            || name.ends_with(".so")
            || name.ends_with(".dylib")
            || name.ends_with(".dll")
            || name.ends_with(".pdb")
            || name == "build"
            || name.starts_with(".")
        {
            continue;
        }

        // Treat files without extension as Cargo binaries
        if !name.contains('.') && !name.starts_with('_') {
            #[cfg(target_os = "windows")]
            let binary_name = format!("{}.exe", name);
            #[cfg(not(target_os = "windows"))]
            let binary_name = name.clone();

            // Check that it's actually an executable (not a directory artifact)
            if path.is_file() {
                artifacts.push(Artifact {
                    name: binary_name,
                    local_path: path.to_string_lossy().to_string(),
                    module: None,
                    is_lib: false,
                    is_compressed: false,
                    deploy_path: Some(default_deploy_path.to_string()),
                });
            }
        }
    }

    Ok(())
}

fn create_zip(
    src_dir: &Path,
    dest_zip: &Path,
    filter: Option<&str>,
    junk_paths: bool,
) -> Result<(), String> {
    let output = if let Some(filter_str) = filter {
        let filter_str = filter_str.trim();
        if filter_str.is_empty() {
            return Ok(());
        }

        // 支持多行过滤模式（用户可能在 textarea 里每行一个 pattern）
        let patterns: Vec<&str> = filter_str
            .split('\n')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();

        if patterns.is_empty() {
            return Ok(());
        }

        // 用安全的方式构建 find 命令（避免 shell 注入）
        let mut find_cmd = std::process::Command::new("find");
        find_cmd.arg(".");
        find_cmd.arg("-type").arg("f");
        find_cmd.arg("-maxdepth").arg("1");
        find_cmd.current_dir(src_dir);
        for (i, p) in patterns.iter().enumerate() {
            if i == 0 {
                find_cmd.args(["-name", p]);
            } else {
                find_cmd.args(["-o", "-name", p]);
            }
        }

        let find_output = find_cmd
            .output()
            .map_err(|e| format!("find 命令失败: {}", e))?;

        if !find_output.status.success() {
            let err = String::from_utf8_lossy(&find_output.stderr);
            return Err(format!("查找匹配文件失败: {}", err.trim()));
        }

        let files: Vec<String> = String::from_utf8_lossy(&find_output.stdout)
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.strip_prefix("./").unwrap_or(l).to_string())
            .collect();

        // 没有匹配的文件 → 跳过，不是错误
        if files.is_empty() {
            return Ok(());
        }

        // 通过 stdin pipe 传递文件列表给 zip
        let mut child = std::process::Command::new("zip")
            .arg("-q")
            .arg(if junk_paths { "-j" } else { "" })
            .arg(dest_zip.as_os_str())
            .arg("-@")
            .stdin(std::process::Stdio::piped())
            .current_dir(src_dir)
            .spawn()
            .map_err(|e| format!("zip 启动失败: {}", e))?;

        if let Some(ref mut stdin) = child.stdin {
            for f in files {
                writeln!(stdin, "{}", f).map_err(|e| format!("写入文件列表失败: {}", e))?;
            }
        }

        child
            .wait_with_output()
            .map_err(|e| format!("zip 完成失败: {}", e))?
    } else {
        // 无过滤：压缩整个目录
        let mut cmd = std::process::Command::new("zip");
        cmd.arg("-q");
        cmd.arg("-r");
        cmd.arg(dest_zip);
        cmd.arg(".");
        if junk_paths {
            cmd.arg("-j");
        }
        cmd.current_dir(src_dir);
        cmd.output().map_err(|e| format!("zip 命令失败: {}", e))?
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let exit_code = output.status.code().unwrap_or(-1);
        return Err(format!(
            "zip 失败 (exit={}): {} {}",
            exit_code, stdout, stderr
        ));
    }

    Ok(())
}

// =================== SSH Deploy ===================

/// 计算文件 SHA-256（增量上传对比用）
fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).map_err(|e| format!("打开文件失败: {}", e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("读取文件失败: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// 远端部署清单：{ 远端绝对路径: sha256 }，存于 ${deploy_dir}/.deploy_manifest.json
/// 文件不存在（首次部署）返回空 map
fn read_remote_manifest(
    sftp: &mut ssh2::Sftp,
    manifest_path: &str,
) -> Result<HashMap<String, String>, String> {
    use std::io::Read as _;
    let mut file = match sftp.open(Path::new(manifest_path)) {
        Ok(f) => f,
        Err(_) => return Ok(HashMap::new()), // 首次部署，无清单
    };
    let mut content = String::new();
    if let Err(e) = file.read_to_string(&mut content) {
        return Err(format!("读取部署清单失败: {}", e));
    }
    if content.trim().is_empty() {
        return Ok(HashMap::new());
    }
    serde_json::from_str(&content).map_err(|e| format!("解析部署清单失败: {}", e))
}

fn write_remote_manifest(
    sftp: &mut ssh2::Sftp,
    manifest_path: &str,
    manifest: &HashMap<String, String>,
) -> Result<(), String> {
    use std::io::Write as _;
    let content = serde_json::to_string(manifest).map_err(|e| e.to_string())?;
    let mut file = sftp
        .create(Path::new(manifest_path))
        .map_err(|e| format!("写入部署清单失败: {}", e))?;
    file.write_all(content.as_bytes())
        .map_err(|e| format!("写入部署清单失败: {}", e))?;
    Ok(())
}

/// 备份远端即将被覆盖的文件（仅备份已存在的文件，tar -P 绝对路径打包，供健康检查失败时恢复）
fn backup_remote_files(
    sess: &ssh2::Session,
    deploy_dir_resolved: &str,
    files: &[String],
) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    let base = deploy_dir_resolved.trim_end_matches('/');
    let backup_file = format!("{}/.deploy_backup.tar.gz", base);
    let list_file = format!("{}/.deploy_backup_list", base);
    ssh_exec(sess, &format!("rm -f {}", shell_escape(&backup_file)))?;

    // 生成本次会被覆盖且远端已存在的文件清单（分批避免命令过长）
    ssh_exec(sess, &format!(": > {}", shell_escape(&list_file)))?;
    for chunk in files.chunks(100) {
        let mut cmd = String::new();
        for f in chunk {
            let esc = shell_escape(f);
            cmd.push_str(&format!(
                "if [ -f {esc} ]; then echo {esc} >> {list}; fi; ",
                esc = esc,
                list = shell_escape(&list_file)
            ));
        }
        ssh_exec(sess, cmd.trim_end_matches("; ").trim())?;
    }

    // 清单非空才打包（-P 保留绝对路径，恢复时原路覆盖）
    let tar_cmd = format!(
        "if [ -s {list} ]; then tar -czf {bak} -P -T {list}; fi; rm -f {list}; true",
        list = shell_escape(&list_file),
        bak = shell_escape(&backup_file)
    );
    ssh_exec(sess, &tar_cmd)?;
    Ok(())
}

async fn deploy_to_server(
    srv: &DeployServerConfig,
    artifacts: &[Artifact],
    config: &DeployConfig,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    use ssh2::Session;
    use std::net::TcpStream;

    emit("ssh", "connecting", &format!("连接服务器 {}", srv.host));

    let tcp = TcpStream::connect(format!("{}:{}", srv.host, srv.port))
        .map_err(|e| format!("连接 {}:{} 失败: {}", srv.host, srv.port, e))?;

    let mut sess = Session::new().map_err(|e| format!("创建 SSH session 失败: {}", e))?;
    sess.set_tcp_stream(tcp);
    sess.handshake()
        .map_err(|e| format!("SSH 握手失败: {}", e))?;

    // Authenticate
    if let Some(ref key) = srv.private_key.as_ref().filter(|k| !k.is_empty()) {
        sess.userauth_pubkey_file(&srv.username, None, Path::new(key), srv.password.as_deref())
            .map_err(|e| format!("SSH 密钥认证失败: {}", e))?;
    } else if let Some(ref pw) = srv.password.as_ref().filter(|p| !p.is_empty()) {
        sess.userauth_password(&srv.username, pw)
            .map_err(|e| format!("SSH 密码认证失败: {}", e))?;
    } else {
        return Err("缺少认证信息".to_string());
    }

    let deploy_dir = if srv.deploy_dir.is_empty() {
        if config.deploy_dir.is_empty() {
            return Err(
                "部署路径未配置：请在配置中设置「部署路径」或在服务器节点设置「部署路径」"
                    .to_string(),
            );
        }
        &config.deploy_dir
    } else {
        &srv.deploy_dir
    };

    // Resolve remote home directory for ~ expansion (SFTP doesn't expand ~)
    let remote_home = ssh_exec(&sess, "echo $HOME")
        .unwrap_or_default()
        .trim()
        .to_string();
    let expand_path = |p: &str| -> String {
        if p.starts_with("~/") && !remote_home.is_empty() {
            format!("{}/{}", remote_home.trim_end_matches('/'), &p[2..])
        } else if p == "~" && !remote_home.is_empty() {
            remote_home.clone()
        } else {
            p.to_string()
        }
    };
    // Resolve deploy_dir for SFTP usage (keep original for shell commands)
    let deploy_dir_resolved = expand_path(deploy_dir);

    // Create deploy directory (shell command, ~ works fine)
    let mkdir_cmd = format!("mkdir -p {}", shell_escape(deploy_dir));
    ssh_exec(&sess, &mkdir_cmd)?;

    if config.lib_separate {
        if let Some(ref lib_dir) = config.lib_dir.as_ref().filter(|d| !d.is_empty()) {
            let cmd = format!("mkdir -p {}", shell_escape(lib_dir));
            ssh_exec(&sess, &cmd)?;
        }
    }

    // Create module-specific deploy paths (shell expand ~ fine)
    for artifact in artifacts {
        if let Some(ref dp) = artifact.deploy_path {
            if dp != deploy_dir {
                let cmd = format!("mkdir -p {}", shell_escape(dp));
                ssh_exec(&sess, &cmd)?;
            }
        }
    }

    // Upload via SFTP
    let mut sftp = sess.sftp().map_err(|e| format!("SFTP 初始化失败: {}", e))?;

    // 预计算每个产物的远端目标路径
    let plans: Vec<(usize, String, String)> = artifacts
        .iter()
        .enumerate()
        .map(|(i, artifact)| {
            let target_path = if let Some(ref dp) = artifact.deploy_path {
                let resolved = expand_path(dp);
                if artifact.is_lib {
                    format!("{}/lib", resolved)
                } else {
                    resolved
                }
            } else if artifact.is_lib && config.lib_separate {
                config
                    .lib_dir
                    .as_ref()
                    .map(|ld| expand_path(ld))
                    .unwrap_or_else(|| deploy_dir_resolved.clone())
            } else {
                deploy_dir_resolved.clone()
            };
            let remote_file =
                format!("{}/{}", target_path.trim_end_matches('/'), artifact.name);
            (i, remote_file, target_path)
        })
        .collect();

    // 增量上传：读取远端清单，对比 hash 确定变更文件
    let manifest_path = format!(
        "{}/.deploy_manifest.json",
        deploy_dir_resolved.trim_end_matches('/')
    );
    let mut remote_manifest = if config.incremental_upload {
        match read_remote_manifest(&mut sftp, &manifest_path) {
            Ok(m) => m,
            Err(e) => {
                emit(
                    "ssh",
                    "warning",
                    &format!("读取部署清单失败，本次全量上传: {}", e),
                );
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    let mut changed: Vec<(usize, String, String, Option<String>)> = Vec::new(); // (idx, remote_file, target_path, hash)
    let mut skipped = 0usize;
    for (i, remote_file, target_path) in &plans {
        let hash = if config.incremental_upload {
            match sha256_file(Path::new(&artifacts[*i].local_path)) {
                Ok(h) => Some(h),
                Err(e) => {
                    emit("ssh", "warning", &format!("计算 {} hash 失败: {}", artifacts[*i].name, e));
                    None
                }
            }
        } else {
            None
        };
        let is_changed = match (&hash, remote_manifest.get(remote_file)) {
            (Some(h), Some(rh)) => h != rh,
            _ => true, // 未启用增量 / 无记录 / hash 计算失败 → 上传
        };
        if is_changed {
            changed.push((*i, remote_file.clone(), target_path.clone(), hash));
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        emit(
            "ssh",
            "info",
            &format!(
                "增量上传：{} 个文件未变更跳过，{} 个待上传",
                skipped,
                changed.len()
            ),
        );
    } else {
        emit("ssh", "uploading", &format!("上传 {} 个产物", artifacts.len()));
    }

    // 配置了健康检查时，先备份即将被覆盖的远端文件（失败可自动回滚）
    if config
        .health_check_url
        .as_deref()
        .is_some_and(|u| !u.is_empty())
    {
        let overwrite_files: Vec<String> =
            changed.iter().map(|(_, rf, _, _)| rf.clone()).collect();
        if let Err(e) = backup_remote_files(&sess, &deploy_dir_resolved, &overwrite_files) {
            emit(
                "ssh",
                "warning",
                &format!("备份远端文件失败（部署继续，但健康检查失败时无法自动回滚）: {}", e),
            );
        }
    }

    for (i, remote_file, target_path, _) in &changed {
        let artifact = &artifacts[*i];
        emit(
            "ssh",
            "uploading",
            &format!(
                "↑ {} ({})",
                artifact.name,
                file_size_display(&artifact.local_path)
            ),
        );

        upload_file(&mut sftp, &artifact.local_path, remote_file)
            .map_err(|e| format!("上传 {} 失败: {}", artifact.name, e))?;

        emit(
            "ssh",
            "success",
            &format!("✅ {} 上传完成 → {}", artifact.name, target_path),
        );

        // Extract compressed artifacts
        if artifact.is_compressed {
            emit(
                "ssh",
                "info",
                &format!("解压 {} → {}", artifact.name, target_path),
            );
            let extract_cmd = format!(
                "cd {} && unzip -o {} && rm -f {}",
                shell_escape(target_path),
                shell_escape(&artifact.name),
                shell_escape(&artifact.name)
            );
            ssh_exec(&sess, &extract_cmd)?;
            emit(
                "ssh",
                "success",
                &format!("✅ {} 解压完成 → {}", artifact.name, target_path),
            );
        }
    }

    // 写回部署清单（记录本次上传文件的新 hash）
    if config.incremental_upload {
        for (_, remote_file, _, hash) in &changed {
            if let Some(h) = hash {
                remote_manifest.insert(remote_file.clone(), h.clone());
            }
        }
        if let Err(e) = write_remote_manifest(&mut sftp, &manifest_path, &remote_manifest) {
            emit(
                "ssh",
                "warning",
                &format!("写入部署清单失败（下次部署将全量上传）: {}", e),
            );
        }
    }

    drop(sftp);
    sess.disconnect(None, "", None).ok();

    Ok(())
}

fn upload_file(sftp: &mut ssh2::Sftp, local_path: &str, remote_path: &str) -> Result<(), String> {
    let mut local_file =
        fs::File::open(local_path).map_err(|e| format!("打开本地文件失败: {}", e))?;

    let mut remote_file = sftp
        .create(Path::new(remote_path))
        .map_err(|e| format!("创建远程文件失败: {}", e))?;

    let mut buf = vec![0u8; 64 * 1024]; // 64KB buffer
    loop {
        let n = local_file
            .read(&mut buf)
            .map_err(|e| format!("读取失败: {}", e))?;
        if n == 0 {
            break;
        }
        remote_file
            .write_all(&buf[..n])
            .map_err(|e| format!("写入失败: {}", e))?;
    }

    Ok(())
}

fn ssh_exec(sess: &ssh2::Session, cmd: &str) -> Result<String, String> {
    let mut channel = sess
        .channel_session()
        .map_err(|e| format!("SSH channel 创建失败: {}", e))?;
    // 直接执行命令，避免 bash -l -c 包装破坏管道/重定向等 shell 特性
    channel
        .exec(cmd)
        .map_err(|e| format!("SSH exec 失败: {}", e))?;

    let mut output = String::new();
    channel.read_to_string(&mut output).ok();
    channel.wait_close().ok();

    let exit_status = channel.exit_status().unwrap_or(-1);
    if exit_status != 0 {
        return Err(format!(
            "SSH 命令失败 (exit {}): cmd={}\noutput={}",
            exit_status,
            cmd,
            output.trim().chars().take(500).collect::<String>()
        ));
    }

    Ok(output)
}

// =================== Restart ===================

/// 健康检查：curl 探活目标 URL，2xx/304 视为健康，失败重试
async fn health_check(
    url: &str,
    timeout_secs: u64,
    retries: u32,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    let retries = retries.max(1);
    for attempt in 1..=retries {
        let output = user_shell_cmd("curl")
            .args([
                "-s",
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                "--max-time",
                &timeout_secs.max(1).to_string(),
                url,
            ])
            .output()
            .await;

        match output {
            Ok(out) if out.status.success() => {
                let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if code.starts_with('2') || code == "304" {
                    return Ok(());
                }
                if attempt < retries {
                    emit(
                        "health",
                        "retrying",
                        &format!(
                            "健康检查返回 {}，等待后重试（{}/{}）",
                            code, attempt, retries
                        ),
                    );
                }
            }
            _ => {
                if attempt < retries {
                    emit(
                        "health",
                        "retrying",
                        &format!("健康检查请求失败，等待后重试（{}/{}）", attempt, retries),
                    );
                }
            }
        }
        if attempt < retries {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
    }
    Err(format!("连续 {} 次探测未通过", retries))
}

/// 自动回滚：恢复远端 .deploy_backup.tar.gz 备份并重新执行重启脚本
async fn rollback_server(
    srv: &DeployServerConfig,
    config: &DeployConfig,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    use ssh2::Session;
    use std::net::TcpStream;

    let label = srv.label.as_deref().unwrap_or("服务器");
    emit(
        "rollback",
        "starting",
        &format!("回滚 {} ({}) ...", label, srv.host),
    );

    let tcp = tokio::task::spawn_blocking({
        let host = srv.host.clone();
        let port = srv.port;
        move || TcpStream::connect(format!("{}:{}", host, port))
    })
    .await
    .map_err(|e| format!("任务失败: {}", e))?
    .map_err(|e| format!("连接 {} 失败: {}", srv.host, e))?;

    let mut sess = Session::new().map_err(|e| format!("SSH session 失败: {}", e))?;
    sess.set_tcp_stream(tcp);
    sess.handshake().map_err(|e| format!("SSH 握手失败: {}", e))?;

    if let Some(ref key) = srv.private_key.as_ref().filter(|k| !k.is_empty()) {
        sess.userauth_pubkey_file(&srv.username, None, Path::new(key), srv.password.as_deref())
            .map_err(|e| format!("认证失败: {}", e))?;
    } else if let Some(ref pw) = srv.password.as_ref().filter(|p| !p.is_empty()) {
        sess.userauth_password(&srv.username, pw)
            .map_err(|e| format!("认证失败: {}", e))?;
    } else {
        return Err("缺少认证信息".to_string());
    }

    // 展开 ~ 取远端部署目录
    let remote_home = ssh_exec(&sess, "echo $HOME")
        .unwrap_or_default()
        .trim()
        .to_string();
    let deploy_dir = if srv.deploy_dir.is_empty() {
        &config.deploy_dir
    } else {
        &srv.deploy_dir
    };
    let deploy_dir_resolved = if deploy_dir.starts_with("~/") && !remote_home.is_empty() {
        format!(
            "{}/{}",
            remote_home.trim_end_matches('/'),
            &deploy_dir[2..]
        )
    } else if deploy_dir == "~" && !remote_home.is_empty() {
        remote_home.clone()
    } else {
        deploy_dir.to_string()
    };

    // 恢复备份（备份不存在说明首次部署前无旧文件，跳过恢复）
    let backup_file = format!(
        "{}/.deploy_backup.tar.gz",
        deploy_dir_resolved.trim_end_matches('/')
    );
    let check = ssh_exec(
        &sess,
        &format!("[ -f {} ] && echo yes || echo no", shell_escape(&backup_file)),
    )?;
    if check.trim() == "yes" {
        ssh_exec(
            &sess,
            &format!(
                "tar -xzf {} -P && rm -f {}",
                shell_escape(&backup_file),
                shell_escape(&backup_file)
            ),
        )?;
        // 清理部署清单：manifest 记录的是回滚前（新版本）的 hash，
        // 不清理会导致下次增量部署误判"未变更"而跳过上传
        let manifest_file = format!(
            "{}/.deploy_manifest.json",
            deploy_dir_resolved.trim_end_matches('/')
        );
        let _ = ssh_exec(
            &sess,
            &format!("rm -f {}", shell_escape(&manifest_file)),
        );
        emit("rollback", "success", &format!("✅ {} ({}) 文件已恢复", label, srv.host));
    } else {
        emit(
            "rollback",
            "warning",
            &format!("{} ({}) 无备份可恢复（首次部署前无旧文件）", label, srv.host),
        );
    }

    // 恢复后重新执行重启脚本，让旧版本生效
    if let Some(ref script) = config.restart_script.as_ref().filter(|s| !s.is_empty()) {
        let build_tool = config.build_tool.as_deref().unwrap_or("maven");
        if !["npm", "pnpm", "yarn"].contains(&build_tool) {
            let _ = ssh_exec(&sess, &format!("bash -l -c {}", shell_escape(script)));
            emit("rollback", "info", "已重新执行重启脚本");
        }
    }

    sess.disconnect(None, "", None).ok();
    Ok(())
}

async fn execute_restart(
    srv: &DeployServerConfig,
    script: &str,
    deploy_dir_fallback: &str,
    emit: &impl Fn(&str, &str, &str),
) -> Result<(), String> {
    use ssh2::Session;
    use std::net::TcpStream;

    let label = srv.label.as_deref().unwrap_or("服务器");
    emit(
        "restart",
        "starting",
        &format!("在 {} ({}) 执行重启脚本", label, srv.host),
    );

    let tcp = TcpStream::connect(format!("{}:{}", srv.host, srv.port))
        .map_err(|e| format!("连接失败: {}", e))?;

    let mut sess = Session::new().map_err(|e| format!("SSH session 失败: {}", e))?;
    sess.set_tcp_stream(tcp);
    sess.handshake()
        .map_err(|e| format!("SSH 握手失败: {}", e))?;

    if let Some(ref key) = srv.private_key.as_ref().filter(|k| !k.is_empty()) {
        sess.userauth_pubkey_file(&srv.username, None, Path::new(key), srv.password.as_deref())
            .map_err(|e| format!("认证失败: {}", e))?;
    } else if let Some(ref pw) = srv.password.as_ref().filter(|p| !p.is_empty()) {
        sess.userauth_password(&srv.username, pw)
            .map_err(|e| format!("认证失败: {}", e))?;
    } else {
        return Err("缺少认证信息".to_string());
    }

    if !sess.authenticated() {
        return Err("SSH 认证失败（密钥或密码不正确）".to_string());
    }

    // 与 Electron 版本对齐：使用 bash -l -c 加载用户环境变量，等待脚本完成
    // 解析脚本路径和参数（第一个是脚本文件，剩余是参数）
    let parts: Vec<&str> = script.trim().split_whitespace().collect();
    let script_file = parts.first().map_or(script, |v| *v);
    let script_args = if parts.len() > 1 {
        parts[1..].join(" ")
    } else {
        "".to_string()
    };

    // 将 ~/ 开头的路径转换为 $HOME/，确保在 bash -l -c 引号内能正确展开
    let script_file = if script_file.starts_with("~/") {
        format!("$HOME/{}", &script_file[2..])
    } else if script_file == "~" {
        "$HOME".to_string()
    } else {
        script_file.to_string()
    };

    // 根据脚本路径决定执行方式（~/ 已解析为 $HOME/，以 / 开头或 $HOME 开头都视为绝对路径）
    let is_absolute = script_file.starts_with('/') || script_file.starts_with("$HOME");
    let exec_cmd = if is_absolute {
        // 绝对路径：直接执行，chmod +x 确保可执行
        if script_args.is_empty() {
            format!(
                "chmod +x {} && bash -l -c '{}' 2>&1",
                script_file, script_file
            )
        } else {
            format!(
                "chmod +x {} && bash -l -c '{} {}' 2>&1",
                script_file, script_file, script_args
            )
        }
    } else {
        // 相对路径：需要先 cd 到 deployDir 再执行
        let restart_deploy_dir = if srv.deploy_dir.is_empty() {
            deploy_dir_fallback
        } else {
            &srv.deploy_dir
        };
        if script_args.is_empty() {
            format!(
                "cd {} && chmod +x {} && bash -l -c '{}' 2>&1",
                shell_escape(restart_deploy_dir),
                script_file,
                script_file
            )
        } else {
            format!(
                "cd {} && chmod +x {} && bash -l -c '{} {}' 2>&1",
                shell_escape(restart_deploy_dir),
                script_file,
                script_file,
                script_args
            )
        }
    };

    emit(
        "restart",
        "info",
        &format!(
            "执行命令: {}",
            exec_cmd.chars().take(120).collect::<String>()
        ),
    );

    // 执行并等待完成（与 Electron sshExec 一致）
    let mut channel = sess
        .channel_session()
        .map_err(|e| format!("创建 SSH channel 失败: {}", e))?;
    channel
        .exec(&exec_cmd)
        .map_err(|e| format!("执行重启命令失败: {}", e))?;

    // 收集输出
    let mut output = String::new();
    use std::io::Read;
    channel.read_to_string(&mut output).ok();
    channel.wait_close().ok();

    let exit_status = channel.exit_status().unwrap_or(-1);
    if exit_status != 0 {
        emit(
            "restart",
            "failed",
            &format!(
                "脚本退出码 {}，输出: {}",
                exit_status,
                output.trim().chars().take(200).collect::<String>()
            ),
        );
        // Non-fatal: 继续执行，不阻断部署流程
    } else {
        emit(
            "restart",
            "success",
            &format!(
                "应用已重启 (输出: {})",
                output.trim().chars().take(200).collect::<String>()
            ),
        );
    }
    sess.disconnect(None, "", None).ok();
    Ok(())
}

fn shell_escape(s: &str) -> String {
    // ~ 需要在引号外展开为 $HOME，否则单引号内的 ~ 不会被 shell 解释
    if s.starts_with('~') {
        let rest = &s[1..];
        if rest.is_empty() {
            "$HOME".to_string()
        } else {
            // rest 部分（如 /app）需要引号保护
            format!("$HOME'{}'", rest.replace('\'', "'\\''"))
        }
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn file_size_display(path: &str) -> String {
    let bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if bytes < 1024 {
        format!("{}B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1}MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

#[allow(dead_code)]
fn file_size_mb(path: &str) -> f64 {
    fs::metadata(path)
        .map(|m| m.len() as f64 / 1024.0 / 1024.0)
        .unwrap_or(0.0)
}

#[cfg(test)]
mod single_deploy_tests {
    use super::*;

    #[test]
    fn git_repo_root_recovers_repo_from_subdir() {
        // git 不可用时跳过（CI 环境差异不应让本用例变红）
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("supertool_gitroot_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("SRC/mall/seller-api")).unwrap();

        let run = |args: &[&str], cwd: &Path| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap()
        };
        assert!(run(&["init", "-q"], &tmp).status.success());
        run(&["config", "user.email", "test@example.com"], &tmp);
        run(&["config", "user.name", "test"], &tmp);

        let sub = tmp.join("SRC/mall/seller-api");
        // 子目录里没有 .git，但仍应解析到仓库根
        assert!(!sub.join(".git").exists());
        let got = git_repo_root(&sub).expect("子目录应解析出仓库根");
        assert_eq!(
            got.canonicalize().ok(),
            tmp.canonicalize().ok(),
            "应解析到仓库根目录"
        );

        // 非仓库目录应返回 None
        let plain = tmp.parent().unwrap().join(format!("supertool_plain_{}", std::process::id()));
        fs::create_dir_all(&plain).unwrap();
        assert_eq!(git_repo_root(&plain), None);

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_dir_all(&plain);
    }

    fn base_config() -> DeployConfig {
        DeployConfig {
            repo_url: String::new(),
            branch: "main".into(),
            local_path: None,
            build_tool: Some("npm".into()),
            build_command: None,
            build_path: None,
            npm_script: Some("build:h5".into()),
            npm_custom_script: None,
            maven_home: None,
            java_home: None,
            npm_home: None,
            node_home: None,
            maven_profile: None,
            maven_settings: None,
            modules: vec![],
            skip_tests: true,
            parent_build_mode: true,
            parent_build_path: None,
            servers: vec![],
            deploy_dir: "/home/nginxWebUI/ui".into(),
            lib_dir: None,
            restart_script: None,
            lib_separate: false,
            build_mode: "local".into(),
            env_vars: HashMap::new(),
            health_check_url: None,
            health_check_timeout: 30,
            health_check_retries: 3,
            output_path: None,
            lib_filter_rules: None,
            incremental_upload: true,
            environment_name: None,
        }
    }

    #[test]
    fn single_deploy_root_prefers_parent_build_path() {
        let mut c = base_config();
        c.parent_build_path = Some("./SRC/front/mall-h5".into());
        let root = single_deploy_root(&c, Path::new("/proj"));
        assert_eq!(root, PathBuf::from("/proj/SRC/front/mall-h5"));

        // 绝对路径 parentBuildPath（存量脏数据）：PathBuf::join 语义下整体替换
        c.parent_build_path = Some("/abs/path".into());
        assert_eq!(single_deploy_root(&c, Path::new("/proj")), PathBuf::from("/abs/path"));

        // 空 parentBuildPath → 回退 buildPath
        c.parent_build_path = Some(String::new());
        c.build_path = Some("sub/dir".into());
        assert_eq!(single_deploy_root(&c, Path::new("/proj")), PathBuf::from("/proj/sub/dir"));

        // 都空 → 项目根
        c.parent_build_path = Some(String::new());
        c.build_path = Some(String::new());
        assert_eq!(single_deploy_root(&c, Path::new("/proj")), PathBuf::from("/proj"));
    }

    #[test]
    fn find_dist_dir_candidates_and_pkg_outdir() {
        let tmp = std::env::temp_dir().join(format!("st-dist-test-{}", std::process::id()));
        fs::create_dir_all(tmp.join("dist/build/h5")).unwrap();
        // 候选按顺序匹配：裸 dist 先命中（uni-app 项目 dist 下同时存在 build/h5 等多端产物时，
        // 取整个 dist 目录打包语义更完整）
        assert_eq!(find_dist_dir(&tmp), Some(tmp.join("dist")));
        fs::remove_dir_all(&tmp).unwrap();

        // package.json build.outDir 优先于裸 build 目录猜测：
        // 自定义 outDir 存在时不应误中其他目录
        let tmp2 = std::env::temp_dir().join(format!("st-dist-pkg-{}", std::process::id()));
        fs::create_dir_all(tmp2.join("output/web")).unwrap();
        fs::write(
            tmp2.join("package.json"),
            r#"{"build": {"outDir": "output/web"}}"#,
        )
        .unwrap();
        assert_eq!(find_dist_dir(&tmp2), Some(tmp2.join("output/web")));
        fs::remove_dir_all(&tmp2).unwrap();
    }

    #[test]
    fn module_label_uses_relative_paths_not_project_name() {
        let mut c = base_config();
        c.parent_build_path = Some("SRC/front/mall-h5".into());
        assert_eq!(single_deploy_module_label(&c), Some("SRC/front/mall-h5".into()));

        c.parent_build_path = None;
        c.build_path = Some("web".into());
        assert_eq!(single_deploy_module_label(&c), Some("web".into()));

        c.build_path = None;
        assert_eq!(single_deploy_module_label(&c), None);
    }

    #[test]
    fn collect_npm_mobile_prefers_explicit_output_path() {
        // 前端 uni-app 单体：产物在 build/h5（非固定 dist 候选），必须走配置级 outputPath
        let tmp = std::env::temp_dir().join(format!("st-collect-h5-{}", std::process::id()));
        fs::create_dir_all(tmp.join("build/h5")).unwrap();
        fs::write(tmp.join("build/h5/index.html"), "<!doctype html>").unwrap();

        let mut c = base_config(); // npm + parent_build_mode
        c.parent_build_path = None; // 构建目录=代码目录本身
        c.output_path = Some("build/h5".into());
        let artifacts = collect_artifacts(&tmp, &c, &|_: &str, _: &str, _: &str| {}).unwrap();

        // 产物应为 build/h5 压缩包，且 module 标识为项目根名
        assert_eq!(artifacts.len(), 1);
        assert!(artifacts[0].name.ends_with(".zip"), "got {}", artifacts[0].name);
        assert!(artifacts[0].is_compressed);
        assert!(Path::new(&artifacts[0].local_path).exists());

        // 未配置 outputPath 时回退 find_dist_dir：候选 "build" 会命中 build 目录，
        // 打包整个 build/（含非 h5 内容）→ 正是需要显式产物目录的原因
        let mut c2 = base_config();
        c2.parent_build_path = None;
        c2.output_path = None;
        let artifacts2 = collect_artifacts(&tmp, &c2, &|_: &str, _: &str, _: &str| {}).unwrap();
        assert_eq!(artifacts2.len(), 1);
        assert!(artifacts2[0].name.starts_with("build"), "got {}", artifacts2[0].name);

        let _ = fs::remove_file(&artifacts[0].local_path);
        let _ = fs::remove_file(&artifacts2[0].local_path);
        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn module_deploy_path_is_incremental() {
        let mut c = base_config();
        c.deploy_dir = "/home/nginxWebUI/ui".to_string();
        let mut m = DeployModuleConfig {
            name: Some("seller".into()),
            path: Some("SRC/front/seller".into()),
            build_path: None,
            build_command: None,
            build_tool: None,
            output_path: None,
            artifact_name: None,
            artifact_type: None,
            lib_filter_rules: None,
            deploy_order: 0,
            deploy_path: None,
            enabled: true,
        };
        // 未设置 → 全局目录
        assert_eq!(module_deploy_path(&c, &m), "/home/nginxWebUI/ui");
        // 相对子路径 → 拼到全局目录后
        m.deploy_path = Some("pre-corp".into());
        assert_eq!(module_deploy_path(&c, &m), "/home/nginxWebUI/ui/pre-corp");
        // 带斜杠的相对路径
        m.deploy_path = Some("staging/pre-corp".into());
        assert_eq!(
            module_deploy_path(&c, &m),
            "/home/nginxWebUI/ui/staging/pre-corp"
        );
        // 绝对路径（老配置兼容）→ 原样
        m.deploy_path = Some("/opt/apphome/seller".into());
        assert_eq!(module_deploy_path(&c, &m), "/opt/apphome/seller");
        // ~ 开头绝对路径 → 原样
        m.deploy_path = Some("~/apphome".into());
        assert_eq!(module_deploy_path(&c, &m), "~/apphome");
    }

    #[test]
    fn collect_multi_frontend_falls_back_to_dist_without_output_path() {
        // 多模块前端：模块行未填 outputPath 时应自动回退扫描 dist，避免静默无产物
        let tmp = std::env::temp_dir().join(format!("st-multi-dist-{}", std::process::id()));
        fs::create_dir_all(tmp.join("web/dist")).unwrap();
        fs::write(tmp.join("web/dist/index.html"), "<!doctype html>").unwrap();

        let m = DeployModuleConfig {
            name: Some("web".into()),
            path: Some("web".into()), // 构建目录=模块路径（package.json 所在）
            build_path: None,
            build_command: None,
            build_tool: Some("npm".into()),
            output_path: None, // 未填产物子目录 → 走 dist 回退
            artifact_name: None,
            artifact_type: Some("dist".into()),
            lib_filter_rules: None,
            deploy_order: 0,
            deploy_path: None,
            enabled: true,
        };
        let mut c = base_config();
        c.parent_build_mode = false;
        c.modules = vec![m];
        let artifacts = collect_artifacts(&tmp, &c, &|_: &str, _: &str, _: &str| {}).unwrap();
        assert_eq!(artifacts.len(), 1, "应收集到 dist zip 产物");
        assert!(artifacts[0].name.ends_with(".zip"), "got {}", artifacts[0].name);
        assert!(Path::new(&artifacts[0].local_path).exists());
        let _ = fs::remove_file(&artifacts[0].local_path);
        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn collect_maven_parent_build_collects_from_output_path() {
        // maven 父统一构建（聚合根构建，revision 属性依赖聚合 reactor）：
        // 构建根=集合根（parentBuildPath 空 → localPath），产物在子模块 target（outputPath）
        let tmp = std::env::temp_dir().join(format!("st-maven-out-{}", std::process::id()));
        fs::create_dir_all(tmp.join("mall-server/target")).unwrap();
        fs::write(tmp.join("mall-server/target/mall-server.jar"), "jar").unwrap();

        let mut c = base_config();
        c.build_tool = Some("maven".into());
        c.parent_build_mode = true;
        c.parent_build_path = None; // 聚合根即代码目录
        c.output_path = Some("mall-server/target".into());
        let artifacts = collect_artifacts(&tmp, &c, &|_: &str, _: &str, _: &str| {}).unwrap();
        assert_eq!(artifacts.len(), 1, "应收集到 mall-server.jar");
        assert_eq!(artifacts[0].name, "mall-server.jar");

        // 未配 outputPath 时回退构建根/target（不存在 → 无产物）
        let mut c2 = base_config();
        c2.build_tool = Some("maven".into());
        c2.parent_build_mode = true;
        c2.parent_build_path = None;
        c2.output_path = None;
        let artifacts2 = collect_artifacts(&tmp, &c2, &|_: &str, _: &str, _: &str| {}).unwrap();
        assert!(artifacts2.is_empty(), "聚合根无 target 时应无产物: {:?}", artifacts2);
        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn collect_maven_single_lib_respects_filter_rules() {
        // 单产物 maven + lib 分离：lib.zip 应按配置级 lib_filter_rules 过滤（白名单）
        let tmp = std::env::temp_dir().join(format!("st-libf-{}", std::process::id()));
        fs::create_dir_all(tmp.join("target/lib")).unwrap();
        fs::write(tmp.join("target/app.jar"), "jar").unwrap();
        fs::write(tmp.join("target/lib/spring-core.jar"), "d").unwrap();
        fs::write(tmp.join("target/lib/mysql-connector.jar"), "d").unwrap();

        let mut c = base_config();
        c.build_tool = Some("maven".into());
        c.parent_build_mode = true;
        c.parent_build_path = None;
        c.output_path = None;
        c.lib_separate = true;
        c.lib_filter_rules = Some("spring-*".into());
        let artifacts = collect_artifacts(&tmp, &c, &|_: &str, _: &str, _: &str| {}).unwrap();
        assert_eq!(artifacts.len(), 2, "主 jar + lib.zip");
        let lib = artifacts.iter().find(|a| a.is_lib).expect("应有 lib 产物");
        assert_eq!(lib.name, "main-lib.zip");

        // 校验 zip 内容只含 spring-core.jar（被过滤规则命中）
        let zip_path = Path::new(&lib.local_path);
        let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path).unwrap()).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        assert_eq!(names, vec!["spring-core.jar"]);

        let _ = fs::remove_file(&artifacts[0].local_path);
        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn resolve_module_dir_falls_back_to_last_segment() {
        let tmp = std::env::temp_dir().join(format!("st-mod-{}", std::process::id()));
        // 项目根下只有 base-api（localPath 已是子目录 SRC/mall 的场景）
        fs::create_dir_all(tmp.join("base-api")).unwrap();

        // 存量模块行含仓库前缀：join 双重前缀不存在 → 末段回退命中
        assert_eq!(
            resolve_module_dir(&tmp, Some("SRC/mall/base-api")),
            tmp.join("base-api")
        );
        // 正常相对路径直接命中
        assert_eq!(
            resolve_module_dir(&tmp, Some("base-api")),
            tmp.join("base-api")
        );
        // 完全不存在的路径返回原 join 结果（由调用方报错）
        assert_eq!(
            resolve_module_dir(&tmp, Some("no/such/dir")),
            tmp.join("no/such/dir")
        );
        // 空路径回退项目根本身
        assert_eq!(resolve_module_dir(&tmp, None), tmp);
        assert_eq!(resolve_module_dir(&tmp, Some("  ")), tmp);

        fs::remove_dir_all(&tmp).unwrap();
    }

    // ─── 构建方式（buildMode）：只有显式 git_clone 才克隆 ───

    /// 历史值是 `local` 才本地、其余全克隆 —— 于是 `single` / `maven` / `""` 都不知不觉
    /// 进了 cicd-workspace。这条锁住「默认本地、仅显式克隆」。
    #[test]
    fn only_explicit_git_clone_takes_the_workspace() {
        assert!(is_git_clone_mode("git_clone"));
        assert!(is_git_clone_mode(" git_clone "), "容忍首尾空白（表单回填常见）");
        for legacy in ["local", "single", "maven", "", "  ", "Git_Clone", "gitclone"] {
            assert!(
                !is_git_clone_mode(legacy),
                "历史/拼错的值 {legacy:?} 必须按本地目录构建，不能静默走工作区"
            );
        }
    }

    /// 克隆模式下绝对路径必须折回工作区根：存量 git_clone 配置的 parentBuildPath
    /// 真有写死本机源码绝对路径的（Path::join 会把前缀整体替换掉 → 构建污染本机工作副本）。
    #[test]
    fn clone_mode_folds_absolute_paths_into_the_workspace() {
        let ws = std::env::temp_dir().join(format!("st-ws-fold-{}", std::process::id()));
        fs::create_dir_all(ws.join("SRC/mall/server-api")).unwrap();

        // 绝对路径 → 按存在性取最长尾部（保留工作区内结构）
        assert_eq!(
            resolve_against_clone_root(
                Path::new("/Users/otherdev/projects/mall/SRC/mall/server-api"),
                &ws,
                "--"
            ),
            ws.join("SRC/mall/server-api")
        );
        // 末段回退：只有 server-api 存在时也能命中
        let ws2 = std::env::temp_dir().join(format!("st-ws-fold2-{}", std::process::id()));
        fs::create_dir_all(ws2.join("server-api")).unwrap();
        assert_eq!(
            resolve_against_clone_root(Path::new("/abs/mall/SRC/mall/server-api"), &ws2, "--"),
            ws2.join("server-api")
        );
        // 相对路径原样拼工作区根
        assert_eq!(
            resolve_against_clone_root(Path::new("SRC/mall/server-api"), &ws, "--"),
            ws.join("SRC/mall/server-api")
        );
        // ★ 不存在时绝不能退回绝对路径（那正是"在本机目录构建"的老缺陷）
        let missing = resolve_against_clone_root(Path::new("/abs/nope/missing"), &ws, "--");
        assert!(
            missing.starts_with(&ws),
            "解析结果必须留在工作区内，实际 {}",
            missing.display()
        );

        let _ = fs::remove_dir_all(&ws);
        let _ = fs::remove_dir_all(&ws2);
    }

    /// 单体构建根：克隆模式下 parentBuildPath 是绝对路径也要落回工作区
    #[test]
    fn single_deploy_root_stays_inside_workspace_in_clone_mode() {
        let ws = std::env::temp_dir().join(format!("st-ws-root-{}", std::process::id()));
        fs::create_dir_all(ws.join("SRC/front/mall-h5")).unwrap();

        let mut c = base_config();
        c.build_mode = "git_clone".into();
        c.parent_build_path = Some("/Users/someone/proj/SRC/front/mall-h5".into());
        assert_eq!(
            single_deploy_root_checked(&c, &ws),
            ws.join("SRC/front/mall-h5")
        );

        // 本地模式保持原语义（绝对路径 join 整体替换）
        c.build_mode = "local".into();
        assert_eq!(
            single_deploy_root_checked(&c, &ws),
            PathBuf::from("/Users/someone/proj/SRC/front/mall-h5")
        );

        let _ = fs::remove_dir_all(&ws);
    }

    // ─── 条件字段兜底清理（sanitize）───

    fn sanitize_cfg(overrides: &[(&str, bool)]) -> crate::db::cicd::CicdConfig {
        use crate::db::cicd::CicdConfig;
        let mut c = CicdConfig {
            id: "c1".into(),
            name: "测试".into(),
            deploy_branch: "main".into(),
            maven_settings: Some("~/.m2/settings.xml".into()),
            maven_profile: "prod".into(),
            deploy_path: "/opt/app".into(),
            lib_separate: true,
            restart_script: "./restart.sh".into(),
            health_check_url: None,
            health_check_timeout: 30,
            created_at: String::new(),
            updated_at: String::new(),
            build_tool: Some("maven".into()),
            build_command: Some("mvn clean package".into()),
            build_path: None,
            repo_url: None,
            local_path: Some("/proj".into()),
            npm_script: Some("build".into()),
            npm_custom_script: None,
            maven_home: Some("/opt/maven".into()),
            npm_home: Some("/opt/npm".into()),
            pnpm_home: None,
            yarn_home: None,
            java_home: Some("/opt/jdk".into()),
            node_home: Some("/opt/node".into()),
            servers: None,
            group_name: "未分组".into(),
            last_deployed_at: None,
            parent_build_mode: true,
            parent_build_path: "SRC/mall".into(),
            requires_approval: false,
            git_repo_id: None,
            build_mode: "local".into(),
            environments: None,
            incremental_upload: true,
            health_check_retries: 3,
            output_path: Some("mall-server/target".into()),
            lib_filter_rules: Some("*.jar".into()),
        };
        for (k, v) in overrides {
            match *k {
                "tool" => c.build_tool = if *v { Some("maven".into()) } else { Some("npm".into()) },
                "modes" => {} // placeholder, 不用于本测试
                _ => {}
            }
        }
        c
    }

    #[test]
    fn sanitize_multi_module_clears_monolith_fields() {
        use crate::db::cicd::sanitize_cicd_config_conditional;
        let mut c = sanitize_cfg(&[]);
        c.parent_build_mode = false; // 多模块
        sanitize_cicd_config_conditional(&mut c);
        // 多模块：parentBuildPath / 配置级 outputPath 清空（本次 bug 根因）
        assert_eq!(c.parent_build_path, "");
        assert_eq!(c.output_path, None);
        // maven 专属字段保留
        assert_eq!(c.maven_home.as_deref(), Some("/opt/maven"));
    }

    #[test]
    fn sanitize_non_maven_clears_tool_specific_fields() {
        use crate::db::cicd::{sanitize_cicd_config_conditional, sanitize_snapshot, sanitize_deploy_module_from_snapshot};
        let mut c = sanitize_cfg(&[]);
        c.build_tool = Some("npm".into());
        sanitize_cicd_config_conditional(&mut c);
        // npm：maven 路径、lib 分离、maven profile、restartScript 全部清空
        assert_eq!(c.maven_home, None);
        assert_eq!(c.java_home, None);
        assert_eq!(c.maven_settings, None);
        assert_eq!(c.maven_profile, "");
        assert!(!c.lib_separate);
        assert_eq!(c.lib_filter_rules, None);
        assert_eq!(c.restart_script, "");
        // npm 字段保留
        assert_eq!(c.npm_script.as_deref(), Some("build"));
        // 配置级 buildCommand 非 cargo 清空
        assert_eq!(c.build_command, None);
        // 模块行：非 maven → lib 过滤清空；jar-plus-lib 降级
        let mut m = crate::db::cicd::DeployModule {
            id: "m1".into(),
            config_id: "c1".into(),
            module_name: "seller".into(),
            module_path: "seller-api".into(),
            build_path: Some("SRC/mall".into()),
            build_command: Some("mvn clean package".into()),
            build_tool: None, // 继承全局（npm）
            output_path: Some("target".into()),
            artifact_name: String::new(),
            artifact_type: Some("jar-plus-lib".into()),
            lib_filter_rules: Some("*.jar".into()),
            deploy_order: 1,
            deploy_path: None,
            enabled: true,
            created_at: String::new(),
            updated_at: String::new(),
        };
        let snap = sanitize_snapshot(&c);
        sanitize_deploy_module_from_snapshot(&mut m, &snap);
        assert_eq!(m.lib_filter_rules, None);
        assert_eq!(m.artifact_type.as_deref(), Some("jar"));
        // 非 maven 模块保留 buildPath/buildCommand
        assert_eq!(m.build_path.as_deref(), Some("SRC/mall"));
        // maven 模块：buildCommand 清空；buildPath 保留（2026-11-13 修复：模块构建目录可编辑）
        let mut m2 = crate::db::cicd::DeployModule {
            build_tool: Some("maven".into()),
            build_path: Some("SRC/mall".into()),
            build_command: Some("mvn clean package".into()),
            lib_filter_rules: Some("*.jar".into()),
            ..m
        };
        sanitize_deploy_module_from_snapshot(&mut m2, &snap);
        assert_eq!(m2.build_path.as_deref(), Some("SRC/mall"));
        assert_eq!(m2.build_command, None);
        assert_eq!(m2.lib_filter_rules, None);
    }
}

#[cfg(test)]
mod java_home_validation_tests {
    use super::*;

    /// 无效 JAVA_HOME 判据：macOS Apple stub 目录 /usr 必须判否（这是死锁根因）。
    #[test]
    fn apple_stub_dir_is_rejected() {
        assert!(!is_valid_java_home("/usr"));
        assert!(!is_valid_java_home(""));
        assert!(!is_valid_java_home("   "));
        assert!(!is_valid_java_home("/no/such/jdk"));
    }

    /// homebrew 的 PATH 前缀目录也判否：bin/ 下没有 java。
    #[test]
    fn path_prefix_dir_is_rejected() {
        // 不假设测试机装了 homebrew，只验证「目录存在但无 bin/java」这一事实分支
        let tmp = std::env::temp_dir().join("supertool_java_home_probe");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        assert!(!is_valid_java_home(&tmp.to_string_lossy()));
        let _ = fs::remove_dir_all(&tmp);
    }

    /// 有效判据：目录下造一个 bin/java 即通过。
    #[test]
    fn valid_java_home_is_accepted() {
        let tmp = std::env::temp_dir().join(format!(
            "supertool_java_home_ok_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("bin")).unwrap();
        fs::write(tmp.join("bin/java"), b"#!/bin/sh\n").unwrap();
        assert!(is_valid_java_home(&tmp.to_string_lossy()));
        let _ = fs::remove_dir_all(&tmp);
    }
}

#[cfg(test)]
mod build_tool_resolution_tests {
    use super::*;

    fn mk_module(build_tool: Option<&str>) -> DeployModuleConfig {
        DeployModuleConfig {
            name: Some("buyer-api".to_string()),
            path: Some("buyer-api".to_string()),
            build_path: None,
            build_command: None,
            build_tool: build_tool.map(|s| s.to_string()),
            output_path: None,
            artifact_name: None,
            artifact_type: None,
            lib_filter_rules: None,
            deploy_order: 0,
            deploy_path: None,
            enabled: true,
        }
    }

    fn mk_config(build_tool: Option<&str>) -> DeployConfig {
        let mut c: DeployConfig = serde_json::from_value(serde_json::json!({
            "repoUrl": "", "branch": "main", "deployDir": "/tmp",
            "buildMode": "local", "parentBuildMode": false, "libSeparate": false,
            "skipTests": false, "modules": [], "servers": []
        }))
        .expect("DeployConfig 应可从最小 JSON 构造");
        c.build_tool = build_tool.map(|s| s.to_string());
        c
    }

    /// 复现线上错误：模块 build_tool 落库为 Some("") 时必须回退到配置级，
    /// 而不是让 tool="" 命中默认分支报「不支持的构建工具: 」（冒号后为空）。
    #[test]
    fn empty_module_tool_falls_back_to_config() {
        let m = mk_module(Some(""));
        let cfg = mk_config(Some("maven"));
        // is_maven_module 是最先被调用的判定：空串必须视为"未指定"并继承全局 maven
        assert!(is_maven_module(&m, &cfg), "空串模块工具应继承配置级 maven");

        let m2 = mk_module(Some("   "));
        assert!(is_maven_module(&m2, &cfg), "纯空白也应视为未指定");

        let m3 = mk_module(None);
        assert!(is_maven_module(&m3, &cfg), "None 继承配置级 maven");
    }

    #[test]
    fn explicit_module_tool_wins_over_config() {
        let m = mk_module(Some("npm"));
        let cfg = mk_config(Some("maven"));
        assert!(!is_maven_module(&m, &cfg), "模块显式 npm 不应被判为 maven");
    }

    /// 配置级 build_tool 为空串时同样不能命中默认分支。
    #[test]
    fn empty_config_tool_is_not_maven() {
        let m = mk_module(None);
        let cfg = mk_config(Some(""));
        assert!(!is_maven_module(&m, &cfg));
        let cfg_none = mk_config(None);
        assert!(!is_maven_module(&m, &cfg_none));
    }
}

// =================== 部署日志轮转 ===================

/// 保留天数：超过则删除。取 90 天——排查"上个月的部署为什么失败"够用。
pub const DEPLOY_LOG_KEEP_DAYS: u64 = 90;

/// 硬上限文件数：即便都在 90 天内，也不留超过这个数（防高频部署刷爆磁盘）。
pub const DEPLOY_LOG_MAX_FILES: usize = 400;

/// 部署产物保留天数。
///
/// 比日志更长（180 天）：产物是"某次部署实际发出去的东西"，回滚排查时可能要用，
/// 价值高于纯文本日志。只在明显过期后才清。
pub const DEPLOY_ARTIFACT_KEEP_DAYS: u64 = 180;

/// 轮转部署产物目录（每个部署一个子目录）。
///
/// 与日志不同：这里清理的是**目录**，用目录自身 mtime 判断。
/// 只删超过 `keep_days` 的子目录，不设数量上限（产物数量天然等于部署次数，
/// 且单个体积可能很大，按时间清理比按数量更合理）。
/// 任何失败只记日志，绝不影响部署。
pub fn rotate_deploy_artifacts(root: &std::path::Path, keep_days: u64) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };

    let now = std::time::SystemTime::now();
    let cutoff = std::time::Duration::from_secs(keep_days.saturating_mul(86400));
    let mut removed = 0usize;
    let mut freed = 0u64;

    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_dir() {
            continue;
        }
        let too_old = now
            .duration_since(meta.modified().unwrap_or(now))
            .map(|age| age > cutoff)
            .unwrap_or(false);
        if !too_old {
            continue;
        }
        // 先算体积再删（删完就查不到了）
        let size = dir_size(&path);
        if std::fs::remove_dir_all(&path).is_ok() {
            removed += 1;
            freed += size;
        }
    }

    if removed > 0 {
        log::info!(
            "[Deploy] 部署产物轮转：删除 {} 个超期目录，释放 {:.1} MB",
            removed,
            freed as f64 / 1024.0 / 1024.0
        );
    }
}

/// 递归计算目录体积（用于日志统计；失败返回 0）。
fn dir_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for e in entries.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            total += dir_size(&e.path());
        } else {
            total += meta.len();
        }
    }
    total
}

/// 轮转部署日志目录（按 mtime 删除过多的旧文件）。
///
/// **只删文件，不删数据库记录**（记录很小，且是部署历史的一部分）。
/// 数据库里引用已删文件的记录，前端展示时会话当"日志文件已清理"——这比
/// 让磁盘无限增长更好，也和 `deploy_logs.logFilePath` 的既有语义一致。
///
/// 任何失败都只记日志，绝不影响部署本身。
pub fn rotate_deploy_logs(dir: &std::path::Path, keep_days: u64, max_files: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    let now = std::time::SystemTime::now();
    let mut files: Vec<(std::path::PathBuf, std::time::SystemTime, u64)> = Vec::new();

    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        // 只处理 .log，避免误删目录里的其他东西
        if path.extension().and_then(|s| s.to_str()) != Some("log") {
            continue;
        }
        let mtime = meta.modified().unwrap_or(now);
        files.push((path, mtime, meta.len()));
    }

    // 1) 超过保留天数的直接删
    let mut removed_days = 0u64;
    let mut freed = 0u64;
    let cutoff = std::time::Duration::from_secs(keep_days.saturating_mul(86400));
    files.retain(|(path, mtime, size)| {
        let too_old = now
            .duration_since(*mtime)
            .map(|age| age > cutoff)
            .unwrap_or(false);
        if too_old {
            if std::fs::remove_file(path).is_ok() {
                removed_days += 1;
                freed += *size;
                return false;
            }
        }
        true
    });

    // 2) 仍然超过文件数上限 → 按 mtime 从旧到新删
    let mut removed_count = 0usize;
    if files.len() > max_files {
        files.sort_by_key(|(_, mtime, _)| *mtime);
        let excess = files.len() - max_files;
        for (path, _, size) in files.iter().take(excess) {
            if std::fs::remove_file(path).is_ok() {
                removed_count += 1;
                freed += *size;
            }
        }
    }

    if removed_days > 0 || removed_count > 0 {
        log::info!(
            "[Deploy] 部署日志轮转：删除 {} 个超期 + {} 个超量，共释放 {:.1} MB",
            removed_days,
            removed_count,
            freed as f64 / 1024.0 / 1024.0
        );
    }
}

#[cfg(test)]
mod deploy_log_rotation_tests {
    //! 部署日志轮转（2026-12-03 实测：用户目录堆到 137MB / 771 文件且无任何清理）。
    use super::*;
    use std::time::{Duration, SystemTime};

    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "deploylog_{}_{}_{}",
            tag,
            std::process::id(),
            SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_aged(dir: &std::path::Path, name: &str, days: u64) {
        let p = dir.join(name);
        std::fs::write(&p, vec![b'x'; 1024]).unwrap();
        let old = SystemTime::now() - Duration::from_secs(days * 86400);
        let f = std::fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(old).unwrap();
    }

    /// 超过保留天数的日志应被删除。
    #[test]
    fn removes_logs_older_than_keep_days() {
        let dir = tmp_dir("old");
        write_aged(&dir, "old-120d.log", 120);
        write_aged(&dir, "keep-10d.log", 10);

        rotate_deploy_logs(&dir, 90, 400);

        assert!(!dir.join("old-120d.log").exists(), "超过 90 天的日志应删除");
        assert!(dir.join("keep-10d.log").exists(), "保留期内的日志不能删");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 超过文件数上限时应按最旧优先删除。
    #[test]
    fn enforces_max_file_count() {
        let dir = tmp_dir("count");
        for i in 0..10 {
            write_aged(&dir, &format!("f{}.log", i), 100 - i as u64); // i 越大越新
        }
        rotate_deploy_logs(&dir, 3650, 5); // 天数放宽，只测数量上限

        let remaining = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).count();
        assert_eq!(remaining, 5, "不得超过 max_files");
        // 最新的应保留
        assert!(dir.join("f9.log").exists(), "最新文件必须保留");
        assert!(!dir.join("f0.log").exists(), "最旧文件应被删除");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 非 .log 文件不得被删除（防误删目录内其他内容）。
    #[test]
    fn never_touches_non_log_files() {
        let dir = tmp_dir("other");
        write_aged(&dir, "important.txt", 999);
        std::fs::write(dir.join("notes.md"), b"keep").unwrap();

        rotate_deploy_logs(&dir, 1, 0);

        assert!(dir.join("important.txt").exists(), "非 .log 文件绝不能删");
        assert!(dir.join("notes.md").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 目录不存在时不得 panic（首次部署前目录还没建）。
    #[test]
    fn missing_dir_is_harmless() {
        let missing = std::env::temp_dir().join("definitely_not_exists_xyz_123");
        rotate_deploy_logs(&missing, 90, 400); // 不应 panic
    }

    /// 保留期内且未超量的文件一个都不能少（防止轮转把正常日志清空）。
    #[test]
    fn keeps_everything_within_limits() {
        let dir = tmp_dir("keepall");
        for i in 0..5 {
            write_aged(&dir, &format!("k{}.log", i), 1);
        }
        rotate_deploy_logs(&dir, 90, 400);
        let n = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).count();
        assert_eq!(n, 5, "全部在保留期内且未超量时不得删除任何文件");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod deploy_artifact_rotation_tests {
    //! 部署产物轮转（与日志同源：每次部署建一个子目录，原本不清理）。
    use super::*;
    use std::time::{Duration, SystemTime};

    fn tmp_root(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "artrot_{}_{}_{}",
            tag,
            std::process::id(),
            SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_aged_dir(root: &std::path::Path, name: &str, days: u64) {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("app.jar"), vec![b'x'; 1024]).unwrap();
        let old = SystemTime::now() - Duration::from_secs(days * 86400);
        // 改目录 mtime 需要作用于目录本身
        let f = std::fs::File::open(&d).unwrap();
        f.set_modified(old).unwrap();
    }

    #[test]
    fn removes_expired_artifact_dirs() {
        let root = tmp_root("old");
        make_aged_dir(&root, "deploy-old", 200);
        make_aged_dir(&root, "deploy-new", 5);

        rotate_deploy_artifacts(&root, 180);

        assert!(!root.join("deploy-old").exists(), "超 180 天的产物目录应删除");
        assert!(root.join("deploy-new").exists(), "保留期内的不能删");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn keeps_dirs_within_keep_days() {
        let root = tmp_root("keep");
        for i in 0..3 {
            make_aged_dir(&root, &format!("d{}", i), 10);
        }
        rotate_deploy_artifacts(&root, 180);
        let n = std::fs::read_dir(&root).unwrap().filter_map(|e| e.ok()).count();
        assert_eq!(n, 3, "全部在保留期内时不得删除");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_root_is_harmless() {
        rotate_deploy_artifacts(std::path::Path::new("/nonexistent/art/xyz"), 180);
    }

    #[test]
    fn does_not_touch_loose_files() {
        let root = tmp_root("files");
        std::fs::write(root.join("loose.txt"), b"keep").unwrap();
        rotate_deploy_artifacts(&root, 1);
        assert!(root.join("loose.txt").exists(), "散落的文件不该被删（只清目录）");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dir_size_counts_nested() {
        let root = tmp_root("size");
        let nested = root.join("a/b");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("x.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(root.join("a/y.bin"), vec![0u8; 50]).unwrap();
        assert_eq!(dir_size(&root), 150, "应递归统计嵌套内容");
        let _ = std::fs::remove_dir_all(&root);
    }
}


#[cfg(test)]
mod branch_remote_prefix_tests {
    use super::strip_branch_remote_prefix;

    #[test]
    fn strips_origin_and_remotes_origin_prefixes() {
        assert_eq!(strip_branch_remote_prefix("remotes/origin/release-dev"), "release-dev");
        assert_eq!(strip_branch_remote_prefix("origin/release-dev"), "release-dev");
        assert_eq!(strip_branch_remote_prefix("release-dev"), "release-dev");
        assert_eq!(strip_branch_remote_prefix("main"), "main");
    }
}
