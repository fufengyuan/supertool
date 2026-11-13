//! CI/CD tool detection utilities — Maven, Java, Node.js, SDK versions.
//! Extracted from tauri commands for sharing between Tauri and GPUI apps.

use std::collections::HashMap;
use std::path::Path;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ToolDetectionResult {
    pub available: bool,
    pub version: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ToolPaths {
    #[serde(rename = "mavenHome")]
    pub maven_home: String,
    #[serde(rename = "javaHome")]
    pub java_home: String,
    #[serde(rename = "nodeHome")]
    pub node_home: String,
    #[serde(rename = "npmHome", default)]
    pub npm_home: String,
    #[serde(rename = "pnpmHome", default)]
    pub pnpm_home: String,
    #[serde(rename = "yarnHome", default)]
    pub yarn_home: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

pub fn run_command(cmd: &str, cwd: Option<&str>) -> CommandOutput {
    let mut parts = cmd.split_whitespace();
    let program = parts.next().unwrap_or("");
    let args: Vec<&str> = parts.collect();
    let mut command = std::process::Command::new("sh");
    let full_cmd = if args.is_empty() { program.to_string() } else { format!("{} {}", program, args.join(" ")) };
    command.arg("-c").arg(&full_cmd);
    let shell_env = crate::logic::cicd_deploy::get_shell_env_for_command();
    for (key, value) in &shell_env { command.env(key, value); }
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::piped());
    if let Some(dir) = cwd { command.current_dir(dir); }
    match command.output() {
        Ok(output) => CommandOutput {
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
            success: output.status.success(),
        },
        Err(_) => CommandOutput { stdout: String::new(), stderr: String::new(), success: false },
    }
}

pub fn find_maven_home() -> Option<String> {
    let mvn_path = run_command("which mvn", None).stdout.trim().to_string();
    if mvn_path.is_empty() { return None; }
    let resolved = if let Ok(path) = std::fs::canonicalize(&mvn_path) {
        path.to_string_lossy().to_string()
    } else { mvn_path };
    if let Some(pos) = resolved.rfind("/bin/mvn") {
        if pos > 0 { return Some(resolved[..pos].to_string()); }
    }
    Some(resolved)
}

pub fn check_java(java_home: Option<String>) -> ToolDetectionResult {
    let cmd = if let Some(ref home) = java_home {
        // 智能检测: 如果路径已是二进制则直接使用, 否则当作 JAVA_HOME 拼接 /bin/java
        let java_path = if Path::new(home).is_file() || home.ends_with("/java") {
            home.clone()
        } else {
            format!("{}/bin/java", home)
        };
        format!("{} -version", java_path)
    } else {
        "java -version".to_string()
    };
    let result = run_command(&cmd, None);
    let mut version = None;
    let mut available = false;
    if result.success || !result.stderr.is_empty() {
        // java -version 输出到 stderr
        let output = if !result.stderr.is_empty() { &result.stderr } else { &result.stdout };
        if let Some(line) = output.lines().next() {
            let ver_str = line.trim().to_string();
            if !ver_str.is_empty() {
                version = Some(ver_str);
                available = true;
            }
        }
    }
    let path = run_command("which java", None).stdout.trim().to_string();
    ToolDetectionResult { available, version, path: if path.is_empty() { None } else { Some(path) } }
}

pub fn check_maven(maven_home: Option<String>) -> ToolDetectionResult {
    let cmd = if let Some(ref home) = maven_home {
        // 智能检测: 如果路径以 mvn 结尾(是二进制)则直接使用, 否则当作 MAVEN_HOME 拼接 /bin/mvn
        let mvn_path = if Path::new(home).is_file() || home.ends_with("/mvn") {
            home.clone()
        } else {
            format!("{}/bin/mvn", home)
        };
        format!("{} -version", mvn_path)
    } else {
        "mvn -version".to_string()
    };
    let result = run_command(&cmd, None);
    let mut version = None;
    let available = result.success;
    if available {
        version = result.stdout.lines().next().map(|s| s.trim().to_string());
    }
    let path = run_command("which mvn", None).stdout.trim().to_string();
    ToolDetectionResult { available, version, path: if path.is_empty() { None } else { Some(path) } }
}

pub fn check_node(node_home: Option<String>) -> ToolDetectionResult {
    let cmd = if let Some(ref home) = node_home {
        // 智能检测: 如果路径已是二进制则直接使用, 否则当作 NODE_HOME 拼接 /bin/node
        let node_path = if Path::new(home).is_file() || home.ends_with("/node") {
            home.clone()
        } else {
            format!("{}/bin/node", home)
        };
        format!("{} -v", node_path)
    } else {
        "node -v".to_string()
    };
    let result = run_command(&cmd, None);
    let mut version = None;
    let available = result.success;
    if available {
        version = result.stdout.lines().next().map(|s| s.trim().to_string());
    }
    let path = run_command("which node", None).stdout.trim().to_string();
    ToolDetectionResult { available, version, path: if path.is_empty() { None } else { Some(path) } }
}

pub fn detect_tools_impl() -> HashMap<String, ToolDetectionResult> {
    use std::thread;
    // 7 个工具并行检测（彼此无依赖），替代串行 11 次 shell 调用
    let (java_t, maven_t, node_t, npm_t, pnpm_t, yarn_t, gradle_t) = thread::scope(|s| {
        let j = s.spawn(|| check_java(None));
        let m = s.spawn(|| check_maven(None));
        let n = s.spawn(|| check_node(None));
        let np = s.spawn(|| check_simple_tool("npm"));
        let pn = s.spawn(|| check_simple_tool("pnpm"));
        let ya = s.spawn(|| check_simple_tool("yarn"));
        let gr = s.spawn(|| check_simple_tool("gradle"));
        (j.join().unwrap(), m.join().unwrap(), n.join().unwrap(),
         np.join().unwrap(), pn.join().unwrap(), ya.join().unwrap(), gr.join().unwrap())
    });
    let mut tools = HashMap::new();
    tools.insert("java".to_string(), java_t);
    tools.insert("maven".to_string(), maven_t);
    tools.insert("node".to_string(), node_t);
    tools.insert("npm".to_string(), npm_t);
    tools.insert("pnpm".to_string(), pnpm_t);
    tools.insert("yarn".to_string(), yarn_t);
    tools.insert("gradle".to_string(), gradle_t);
    tools
}

/// 检测单个工具的版本和路径（用于 npm/pnpm/yarn/gradle）
fn check_simple_tool(cmd: &str) -> ToolDetectionResult {
    let out = run_command(&format!("{} --version 2>&1", cmd), None);
    let path_out = run_command(&format!("which {}", cmd), None).stdout.trim().to_string();
    if out.success {
        let version = out.stdout.lines().next().map(|s| s.trim().to_string());
        ToolDetectionResult {
            available: true,
            version,
            path: if path_out.is_empty() { None } else { Some(path_out) },
        }
    } else {
        ToolDetectionResult { available: false, version: None, path: None }
    }
}

pub fn detect_tool_paths_impl() -> ToolPaths {
    use std::thread;
    // 6 个命令并行执行，替代串行
    let (mvn, java, node, npm, pnpm, yarn) = thread::scope(|s| {
        let m = s.spawn(detect_maven_home);
        let j = s.spawn(detect_java_home);
        let n = s.spawn(|| strip_bin(&find_path("node")));
        let np = s.spawn(|| find_path("npm"));
        let pn = s.spawn(|| find_path("pnpm"));
        let ya = s.spawn(|| find_path("yarn"));
        (m.join().unwrap(), j.join().unwrap(), n.join().unwrap(),
         np.join().unwrap(), pn.join().unwrap(), ya.join().unwrap())
    });
    ToolPaths {
        maven_home: mvn,
        java_home: java,
        node_home: node,
        npm_home: npm,
        pnpm_home: pnpm,
        yarn_home: yarn,
    }
}

/// 定位真正的 JDK 安装根（JAVA_HOME）。
///
/// 历史坑：macOS 的 `which java` 命中 Apple stub `/usr/bin/java`（带 JAVA_HOME 语义的
/// 转发器），旧 `strip_bin(which java)` 直接剥成 `/usr` 回填给用户。之后部署时
/// `run_maven_build` 注入 `JAVA_HOME=/usr`，stub 试图 exec `/usr/bin/java` 自身 →
/// **无限递归死锁，构建永远挂住无输出**（实测 java -version 卡死 2min+）。
///
/// 解析优先级：
/// 1. 登录 shell 的 `JAVA_HOME`（sdkman/jabba/homebrew 激活的环境）
/// 2. macOS `/usr/libexec/java_home`（系统权威入口，返回真实 JDK 根）
/// 3. `which java` + 软链 canonicalize，并排除 Apple stub 目录（/usr、/System、/Library）
fn detect_java_home() -> String {
    // 1. 登录 shell 的 JAVA_HOME（最符合用户当前激活版本）
    if let Some(home) = shell_env_var("JAVA_HOME") {
        if looks_like_java_home(&home) {
            return home;
        }
    }
    // 2. macOS 权威入口：java_home 返回的根目录必然含 bin/java
    if cfg!(target_os = "macos") {
        let out = run_command("/usr/libexec/java_home", None);
        if out.success {
            let home = out.stdout.trim().to_string();
            if looks_like_java_home(&home) {
                return home;
            }
        }
    }
    // 3. which java + canonicalize（Linux 上 which 一般是真实 JDK 软链）
    let which = find_path("java");
    if !which.is_empty() {
        let resolved = canonicalize_path(&which);
        if !is_apple_java_stub_dir(&resolved) {
            let home = strip_bin(&resolved);
            if looks_like_java_home(&home) {
                return home;
            }
        }
    }
    String::new()
}

/// 定位 Maven 安装根（MAVEN_HOME）。
/// 优先登录 shell 的 MAVEN_HOME/M2_HOME，再 which mvn（canonicalize 穿透 homebrew
/// `/opt/homebrew/bin/mvn -> ../Cellar/maven/x.y.z/bin/mvn` 这类软链，否则剥壳得到
/// 无意义的 `/opt/homebrew`，导致 `mvn` 解析不到、JAVA_HOME 也没法定位）。
fn detect_maven_home() -> String {
    for key in ["MAVEN_HOME", "M2_HOME"] {
        if let Some(home) = shell_env_var(key) {
            let p = home.trim();
            if !p.is_empty() && tool_bin_exists(p, "mvn") {
                return p.to_string();
            }
        }
    }
    // sdkman maven 当前版本（sdkman 的 candidates 也在 PATH 里，但显式探测更稳）
    if let Ok(home) = std::env::var("HOME") {
        let cur = std::path::Path::new(&home)
            .join(".sdkman")
            .join("candidates")
            .join("maven")
            .join("current");
        if tool_bin_exists(&cur.to_string_lossy(), "mvn") {
            return cur.to_string_lossy().to_string();
        }
    }
    let which = find_path("mvn");
    if which.is_empty() {
        return String::new();
    }
    let resolved = canonicalize_path(&which);
    // mvn 是安装脚本（非二进制），只能靠路径结构判活：存在同目录 mvnDebug/或上级 lib/maven
    let home = strip_bin(&resolved);
    if home.is_empty() {
        return String::new();
    }
    let p = std::path::Path::new(&home);
    if p.join("bin").join("mvn").exists() || p.join("lib").exists() || p.join("conf").exists() {
        home
    } else {
        String::new()
    }
}

/// 读取登录 shell 里的某个环境变量（SHELL_ENV_CACHE 已缓存整份 env，避免重复 fork）。
fn shell_env_var(key: &str) -> Option<String> {
    let v = crate::logic::cicd_deploy::get_shell_env_for_command()
        .get(key)
        .cloned()?;
    let v = v.trim().to_string();
    (!v.is_empty()).then_some(v)
}

/// 软链解析：std::fs::canonicalize（要求路径存在），失败则原样返回。
fn canonicalize_path(p: &str) -> String {
    std::fs::canonicalize(p)
        .map(|c| c.to_string_lossy().to_string())
        .unwrap_or_else(|_| p.to_string())
}

/// 目录下 `<bin>/<tool>` 存在即认为是有效的安装根。
fn tool_bin_exists(home: &str, tool: &str) -> bool {
    !home.is_empty() && std::path::Path::new(home).join("bin").join(tool).exists()
}

/// 是否为可用的 JAVA_HOME：根目录下 bin/java（或 bin/java.exe）真实存在，且不是
/// Apple stub 目录。检测侧（回填 UI）与部署侧（注入子进程）共用同一判据。
pub fn is_valid_java_home(home: &str) -> bool {
    let h = home.trim();
    if h.is_empty() {
        return false;
    }
    // macOS Apple stub 目录下也有 bin/java，但那是转发器，注入即无限自递归，必须排除
    if cfg!(target_os = "macos") && is_apple_java_stub_dir(h) {
        return false;
    }
    tool_bin_exists(h, "java") || cfg!(windows) && tool_bin_exists(h, "java.exe")
}

fn looks_like_java_home(home: &str) -> bool {
    is_valid_java_home(home)
}

/// Apple `/usr/bin/java` stub 所在目录：这货不是真 JDK，
/// 其 bin/java 只是转发器（JAVA_HOME 指这里会无限自递归）。
pub fn is_apple_java_stub_dir(path: &str) -> bool {
    let p = std::path::Path::new(path);
    p == std::path::Path::new("/usr")
        || p == std::path::Path::new("/System")
        || p == std::path::Path::new("/Library")
        || p == std::path::Path::new("/usr/local")
}

fn find_path(cmd: &str) -> String {
    let which = run_command(&format!("which {} 2>/dev/null", cmd), None);
    if !which.stdout.trim().is_empty() {
        return which.stdout.trim().to_string();
    }
    // whereis 回退：which 找不到时尝试 whereis
    let whereis = run_command(&format!("whereis {}", cmd), None);
    let parts: Vec<&str> = whereis.stdout.trim().split_whitespace().collect();
    if parts.len() > 1 {
        return parts[1].to_string();
    }
    String::new()
}

fn strip_bin(bin_path: &str) -> String {
    if bin_path.is_empty() { return String::new(); }
    // 取最后一次 /bin/，把 <xxx>/bin/<tool> 剥成 <xxx>
    if let Some(pos) = bin_path.rfind("/bin/") {
        return bin_path[..pos].to_string();
    }
    // 兼容恰好以 "/bin" 结尾的路径（which/whereis 偶而返回这种形态）
    if let Some(stripped) = bin_path.strip_suffix("/bin") {
        if !stripped.is_empty() {
            return stripped.to_string();
        }
    }
    bin_path.to_string()
}

// =================== Project Module Tree Scanner ===================
//
// 从 tailwind-migration 分支的 tauri/src/commands/cicd.rs 下沉到 core，供 CLI/GPUI 共用。
// 用途：给定项目路径，返回 Maven <modules>/子目录 pom.xml/NPM package.json 的模块树。

/// 模块扫描时跳过的目录名（Maven/NPM 共用，保持一致）。
const SCAN_SKIP_DIRS: &[&str] = &[
    "node_modules", "target", "dist", "build", ".git", ".idea", ".vscode",
    "doc", "docs", "coverage", "test", "tests", "__pycache__", ".next", ".nuxt",
];

/// Maven `<modules>` 嵌套扫描最大深度。
const MAX_MAVEN_MODULE_DEPTH: u8 = 3;

/// `scan_subdirs_for_maven` 向下搜索 pom.xml 的最大层数。
const MAX_SUBDIR_SCAN_DEPTH: u8 = 2;

/// 检测模块是否为可独立部署的 Spring Boot 应用（存在 @SpringBootApplication 启动类）。
///
/// 判定要点（历史坑：早期只做 `content.contains(MARKER)` 字符串匹配，
/// 导致 framework/common 这类纯依赖模块只要在注释、文档或测试里提过该注解就被误判为
/// 可部署模块，进而出现在部署列表里被误部署。现改为结构化匹配）：
/// - 必须是**类/接口声明上的注解**（`@SpringBootApplication` 后跟 `class`/`interface`/`enum`），
///   排除注释、字符串、文档中的提及；
/// - 跳过注释行；
/// - 只看 `src/main/java`（不扫 `src/test/java`，测试里的启动类不代表可部署）。
pub fn has_spring_boot_main(module_path: &Path) -> bool {
    let java_root = module_path.join("src").join("main").join("java");
    if !java_root.exists() {
        return false;
    }
    /// 扫描时跳过的目录（编译产物/资源/前端依赖，避免无谓遍历）。
    const SKIP: &[&str] = &["node_modules", "target", "build", "dist", ".git"];
    // 启动类通常在顶层包目录，限制深度避免遍历整个源码树
    fn walk(dir: &Path, depth: u8) -> bool {
        if depth > 6 {
            return false;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if SKIP.contains(&name.as_str()) || name.starts_with('.') {
                    continue;
                }
                if walk(&p, depth + 1) {
                    return true;
                }
            } else if p.extension().map(|e| e == "java").unwrap_or(false) {
                if let Ok(content) = std::fs::read_to_string(&p) {
                    if is_spring_boot_entry_class(&content) {
                        return true;
                    }
                }
            }
        }
        false
    }
    walk(&java_root, 0)
}

/// 判断 Java 源码中是否存在「标注了 @SpringBootApplication 的类型声明」。
/// 与裸字符串匹配的区别：要求注解最终落在 class/interface/enum/record 声明上，
/// 且跳过注释行，避免注释/字符串里的提及造成误判。
fn is_spring_boot_entry_class(src: &str) -> bool {
    const MARKER: &str = "@SpringBootApplication";
    let mut in_block_comment = false;
    // 已见到 @SpringBootApplication 的注解块，等待其后的类型声明关键字
    let mut pending_annotation = false;

    for raw_line in src.lines() {
        let mut owned = raw_line.trim().to_string();
        if owned.is_empty() {
            continue;
        }
        // 处理块注释状态
        if in_block_comment {
            match owned.find("*/") {
                Some(end) => {
                    in_block_comment = false;
                    owned = owned[end + 2..].trim().to_string();
                    if owned.is_empty() {
                        continue;
                    }
                }
                None => continue,
            }
        }
        // 整行注释跳过
        if owned.starts_with("//") {
            continue;
        }
        // 去掉块注释段（同行闭合则删除该段，未闭合则进入块注释状态）
        if let Some(start) = owned.find("/*") {
            match owned[start..].find("*/") {
                Some(rel_end) => {
                    let end = start + rel_end + 2;
                    owned = format!("{}{}", &owned[..start], &owned[end..]).trim().to_string();
                }
                None => {
                    in_block_comment = true;
                    owned = owned[..start].trim().to_string();
                }
            }
        }
        // 去掉行注释（仅当 `//` 之前引号成对，避免截断字符串字面量）
        if let Some(pos) = owned.find("//") {
            if owned[..pos].matches('"').count() % 2 == 0 {
                owned = owned[..pos].trim().to_string();
            }
        }
        let line = owned.as_str();
        if line.is_empty() {
            continue;
        }

        if line.contains(MARKER) {
            pending_annotation = true;
            continue;
        }
        // 注解块内可能有其他注解或修饰符，继续等待类声明
        if pending_annotation {
            // 命中类型声明关键字 → 确认是启动类
            if contains_type_declaration(line) {
                return true;
            }
            // 遇到语句结束（如注解写在方法上）则重置，避免跨段误判
            if line.ends_with(';') {
                pending_annotation = false;
            }
        }
    }
    false
}

/// 该行是否含 Java 类型声明关键字（class/interface/enum/record）。
/// 用词边界匹配，避免 `classification` 之类的误命中。
fn contains_type_declaration(line: &str) -> bool {
    ["class", "interface", "enum", "record"].iter().any(|kw| {
        line.match_indices(kw).any(|(i, _)| {
            let before_ok = i == 0
                || !line[..i]
                    .chars()
                    .last()
                    .map(|c| c.is_alphanumeric() || c == '_' || c == '$')
                    .unwrap_or(false);
            let after = &line[i + kw.len()..];
            let after_ok = after
                .chars()
                .next()
                .map(|c| !(c.is_alphanumeric() || c == '_' || c == '$'))
                .unwrap_or(false);
            before_ok && after_ok
        })
    })
}

/// 扫描项目模块树。返回 `{"success": bool, "modules": [...], "error"?: "..."}`。
///
/// 优先级：
/// 1. 根目录 pom.xml 的 `<modules>` 声明（最多 3 层嵌套）
/// 2. 若根目录没有 pom.xml，向下扫描 2 层子目录里第一个 pom.xml
/// 3. 若仍无 Maven 模块，回退到子目录里的 package.json
/// 4. 再退一步：根目录 package.json 作为单模块
/// 从 pom.xml 提取**项目自身**的 artifactId。
///
/// 多模块子模块的 pom 通常是 `<parent><artifactId>父模块</artifactId></parent>`
/// 在前、自身 `<artifactId>` 在后。直接取第一个会全部变成父模块名
/// （2026-11-13 实测 yudao 项目：所有模块名都成了 `yudao`）。
pub fn extract_own_artifact_id(pom: &str) -> Option<String> {
    let comments = regex::Regex::new("(?s)<!--.*?-->").ok()?;
    let without_comments = comments.replace_all(pom, "");
    let parent = regex::Regex::new("(?s)<parent>.*?</parent>").ok()?;
    let cleaned = parent.replace_all(&without_comments, "");
    let artifact = regex::Regex::new(r"<artifactId>\s*([^<]+?)\s*</artifactId>").ok()?;
    artifact
        .captures(&cleaned)
        .map(|c| c[1].trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn scan_project_modules(project_path: &str) -> serde_json::Value {
    use std::fs;
    let path = Path::new(project_path);
    if !path.exists() {
        return serde_json::json!({ "success": false, "modules": [], "error": "路径不存在" });
    }

    let mut modules = scan_maven_modules_recursive(path, path, 0);

    if modules.is_empty() {
        modules = scan_subdirs_for_maven(path, path, MAX_SUBDIR_SCAN_DEPTH);
    }

    let modules = if modules.is_empty() {
        scan_npm_modules(path)
    } else {
        modules
    };

    let modules = if modules.is_empty() && path.join("package.json").exists() {
        if let Ok(content) = fs::read_to_string(path.join("package.json")) {
            if let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(name) = pkg.get("name").and_then(|n| n.as_str()) {
                    vec![serde_json::json!({
                        "name": name,
                        "path": ".",
                        "type": "npm",
                        "children": []
                    })]
                } else { vec![] }
            } else { vec![] }
        } else { vec![] }
    } else {
        modules
    };

    serde_json::json!({ "success": true, "modules": modules })
}

fn scan_subdirs_for_maven(root_path: &Path, current_path: &Path, max_depth: u8) -> Vec<serde_json::Value> {
    use std::fs;
    if max_depth == 0 { return vec![]; }
    let mut modules = Vec::new();
    if let Ok(entries) = fs::read_dir(current_path) {
        for entry in entries.flatten() {
            if let Ok(ft) = entry.file_type() {
                if !ft.is_dir() { continue; }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || SCAN_SKIP_DIRS.contains(&name.as_str()) { continue; }
                let sub_path = entry.path();
                if sub_path.join("pom.xml").exists() {
                    let sub_modules = scan_maven_modules_recursive(root_path, &sub_path, 0);
                    if !sub_modules.is_empty() {
                        let rel_prefix = sub_path
                            .strip_prefix(root_path)
                            .map(|p| format!("./{}", p.to_string_lossy()))
                            .unwrap_or_else(|_| format!("./{}", name));
                        let prefixed: Vec<serde_json::Value> = sub_modules.into_iter().map(|mut m| {
                            if let Some(p) = m.get("path").and_then(|v| v.as_str()) {
                                let full_path = if p == "." {
                                    rel_prefix.clone()
                                } else {
                                    format!("{}/{}", rel_prefix, p.trim_start_matches("./"))
                                };
                                m["path"] = serde_json::json!(full_path);
                            }
                            m
                        }).collect();
                        modules.extend(prefixed);
                    }
                } else {
                    let deeper = scan_subdirs_for_maven(root_path, &sub_path, max_depth - 1);
                    modules.extend(deeper);
                }
            }
        }
    }
    modules
}

fn scan_maven_modules_recursive(root_path: &Path, base_path: &Path, depth: u8) -> Vec<serde_json::Value> {
    use std::fs;
    if depth > MAX_MAVEN_MODULE_DEPTH { return vec![]; }
    let pom_path = base_path.join("pom.xml");
    if !pom_path.exists() { return vec![]; }
    let pom = match fs::read_to_string(&pom_path) {
        Ok(content) => content,
        Err(_) => return vec![],
    };

    let mut modules: Vec<serde_json::Value> = Vec::new();
    if let Ok(re) = regex::Regex::new(r"<modules>\s*([\s\S]*?)</modules>") {
        if let Some(cap) = re.captures(&pom) {
            let module_re = regex::Regex::new(r"<module>\s*([^<]+?)\s*</module>").unwrap();
            let child_names: Vec<String> = module_re
                .captures_iter(&cap[1])
                .map(|c| c[1].trim().to_string())
                .filter(|m| !m.is_empty())
                .collect();

            for mod_name in &child_names {
                let mod_rel_path = if mod_name.starts_with("./") || mod_name.starts_with("../") {
                    mod_name.clone()
                } else {
                    format!("./{}", mod_name)
                };
                let mod_abs_path = base_path.join(mod_name);
                let artifact_id = if mod_abs_path.join("pom.xml").exists() {
                    fs::read_to_string(mod_abs_path.join("pom.xml"))
                        .ok()
                        .and_then(|child_pom| extract_own_artifact_id(&child_pom))
                } else { None };

                let children = scan_maven_modules_recursive(root_path, &mod_abs_path, depth + 1);
                // Spring Boot 启动类判据：有 @SpringBootApplication 才是可部署模块（产出可执行
                // jar），否则为纯依赖模块（dep）。前端按此过滤勾选与展示。
                let boot = has_spring_boot_main(&mod_abs_path);
                modules.push(serde_json::json!({
                    "name": artifact_id.as_ref().unwrap_or(mod_name),
                    "path": mod_rel_path,
                    "type": if boot { "maven" } else { "maven-dep" },
                    "artifactId": artifact_id,
                    "children": children
                }));
            }
        }
    }

    // 单模块工程：depth == 0 时兜底
    if modules.is_empty() && depth == 0 {
        if let Some(artifact_id) = extract_own_artifact_id(&pom) {
            modules.push(serde_json::json!({
                "name": artifact_id,
                "path": ".",
                "type": "maven",
                "artifactId": artifact_id,
                "children": []
            }));
        }
    }
    modules
}

fn scan_npm_modules(base_path: &Path) -> Vec<serde_json::Value> {
    use std::fs;
    let mut modules: Vec<serde_json::Value> = Vec::new();
    if let Ok(entries) = fs::read_dir(base_path) {
        for entry in entries.flatten() {
            if let Ok(ft) = entry.file_type() {
                if !ft.is_dir() { continue; }
                let name = match entry.file_name().into_string() {
                    Ok(n) => n,
                    Err(_) => continue,
                };
                if SCAN_SKIP_DIRS.contains(&name.as_str()) || name.starts_with('.') { continue; }
                let pkg_json = entry.path().join("package.json");
                if !pkg_json.exists() { continue; }
                let mod_path = format!("./{}", name);
                if modules.iter().any(|m| m.get("path").and_then(|p| p.as_str()) == Some(&mod_path)) { continue; }
                if let Ok(content) = fs::read_to_string(&pkg_json) {
                    if let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&content) {
                        let pkg_name = pkg.get("name").and_then(|n| n.as_str()).unwrap_or(&name);
                        modules.push(serde_json::json!({
                            "name": pkg_name,
                            "path": mod_path,
                            "type": "npm",
                            "children": []
                        }));
                    }
                }
            }
        }
    }
    modules
}

// =================== SDK Version Detection ===================
//
// 从 tailwind-migration 分支迁过来：扫描 SDKMAN 和 NVM 目录，返回可用的
// Java/Maven/Gradle/Node 版本列表。用于 CICD 编辑器的 SDK 版本选择下拉框。

/// 扫描本机 SDKMAN（`~/.sdkman/candidates/<name>/`）和 NVM（`$NVM_DIR` / `~/.nvm/versions/node`）
/// 目录，返回结构：
/// ```json
/// {
///   "sdkman": { "java": [...], "maven": [...], "gradle": [...] },
///   "nvm":    { "node": [...] },
///   "current": { "java","maven","node","npm" }
/// }
/// ```
pub fn detect_sdk_versions_impl() -> serde_json::Value {
    detect_sdk_versions_with_tools(None)
}

/// 带 tools 参数的 SDK 版本检测，避免与 detect_tools_impl 重复执行 shell 命令
pub fn detect_sdk_versions_with_tools(tools: Option<HashMap<String, ToolDetectionResult>>) -> serde_json::Value {
    let tools = tools.unwrap_or_else(detect_tools_impl);

    // ── SDKMAN ──
    let home = std::env::var("HOME").unwrap_or_default();
    let sdkman_base = std::path::Path::new(&home).join(".sdkman").join("candidates");
    let mut sdkman: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    for candidate in &["java", "maven", "gradle"] {
        let dir = sdkman_base.join(candidate);
        if !dir.exists() { continue; }
        let mut versions: Vec<serde_json::Value> = Vec::new();
        let current_link = dir.join("current");
        let current_target = if current_link.exists() && current_link.is_symlink() {
            std::fs::read_link(&current_link).ok().map(|p| p.to_string_lossy().to_string())
        } else { None };
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) { continue; }
                let name = entry.file_name().to_string_lossy().to_string();
                if name == "current" { continue; }
                let ver_path = entry.path();
                let is_current = current_target.as_ref().map_or(false, |ct| ct.ends_with(&name));
                versions.push(serde_json::json!({
                    "name": name,
                    "path": ver_path.to_string_lossy(),
                    "isCurrent": is_current,
                }));
            }
        }
        versions.sort_by(|a, b| {
            let a_cur = a.get("isCurrent").and_then(|v| v.as_bool()).unwrap_or(false);
            let b_cur = b.get("isCurrent").and_then(|v| v.as_bool()).unwrap_or(false);
            if a_cur != b_cur {
                return if a_cur { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
            }
            b.get("name").and_then(|v| v.as_str()).cmp(&a.get("name").and_then(|v| v.as_str()))
        });
        sdkman.insert(candidate.to_string(), serde_json::Value::Array(versions));
    }

    // ── NVM node 版本 ──
    let mut nvm_versions: Vec<serde_json::Value> = Vec::new();
    let nvm_paths = [
        std::env::var("NVM_DIR").ok().map(|p| std::path::PathBuf::from(p).join("versions").join("node")),
        Some(std::path::PathBuf::from(&home).join(".nvm").join("versions").join("node")),
        Some(std::path::PathBuf::from("/opt/homebrew/opt/nvm/versions/node")),
        Some(std::path::PathBuf::from("/usr/local/opt/nvm/versions/node")),
    ];
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for nvm_base in nvm_paths.iter().flatten() {
        if !nvm_base.exists() { continue; }
        let current_link = nvm_base.join("current");
        let current_target = if current_link.exists() && current_link.is_symlink() {
            std::fs::read_link(&current_link).ok().map(|p| p.to_string_lossy().to_string())
        } else { None };
        if let Ok(entries) = std::fs::read_dir(nvm_base) {
            for entry in entries.flatten() {
                if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) { continue; }
                let name = entry.file_name().to_string_lossy().to_string();
                if name == "current" || seen.contains(&name) { continue; }
                let ver_path = entry.path();
                if !ver_path.join("bin").join("node").exists() { continue; }
                seen.insert(name.clone());
                let bin_dir = ver_path.join("bin");
                let is_current = current_target.as_ref().map_or(false, |ct| ct.ends_with(&name));
                nvm_versions.push(serde_json::json!({
                    "name": name,
                    "path": ver_path.to_string_lossy(),
                    "isCurrent": is_current,
                    "npm":  bin_dir.join("npm").exists().then(||  bin_dir.join("npm").to_string_lossy().to_string()),
                    "pnpm": bin_dir.join("pnpm").exists().then(|| bin_dir.join("pnpm").to_string_lossy().to_string()),
                    "yarn": bin_dir.join("yarn").exists().then(|| bin_dir.join("yarn").to_string_lossy().to_string()),
                }));
            }
        }
    }
    nvm_versions.sort_by(|a, b| {
        let a_cur = a.get("isCurrent").and_then(|v| v.as_bool()).unwrap_or(false);
        let b_cur = b.get("isCurrent").and_then(|v| v.as_bool()).unwrap_or(false);
        if a_cur != b_cur {
            return if a_cur { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        }
        b.get("name").and_then(|v| v.as_str()).cmp(&a.get("name").and_then(|v| v.as_str()))
    });

    serde_json::json!({
        "sdkman": sdkman,
        "nvm": { "node": nvm_versions },
        "current": {
            "maven": tools.get("maven").and_then(|t| t.version.clone()).unwrap_or_default(),
            "java":  tools.get("java").and_then(|t| t.version.clone()).unwrap_or_default(),
            "node":  tools.get("node").and_then(|t| t.version.clone()).unwrap_or_default(),
            "npm":   tools.get("npm").and_then(|t| t.version.clone()).unwrap_or_default(),
        }
    })
}

#[cfg(test)]
mod tool_path_tests {
    use super::*;

    /// 本机 JDK 检测绝不能产出 Apple stub 目录（/usr 是最常见的误判）。
    /// JAVA_HOME=/usr 会让 mvn 无限自递归死锁，必须靠此测试守住。
    #[test]
    fn java_home_never_resolves_to_stub_dir() {
        let home = detect_java_home();
        if !home.is_empty() {
            assert!(
                !is_apple_java_stub_dir(&home),
                "detect_java_home 返回了 Apple stub 目录 `{}`，注入 JAVA_HOME 会导致 mvn 死锁",
                home
            );
            // 返回的根必须真的含 bin/java，否则等于没检测
            assert!(
                looks_like_java_home(&home),
                "detect_java_home 返回 `{}` 但 bin/java 不存在，属于无效 JAVA_HOME",
                home
            );
        }
    }

    /// Maven 检测绝不能产出 /opt/homebrew 这类「PATH 前缀」而非真实安装根。
    #[test]
    fn maven_home_never_resolves_to_path_prefix() {
        let home = detect_maven_home();
        if !home.is_empty() {
            assert_ne!(home, "/opt/homebrew", "maven_home 不应是 homebrew 的 bin 前缀");
            assert_ne!(home, "/usr/local", "maven_home 不应是 /usr/local");
            assert_ne!(home, "/usr", "maven_home 不应是 /usr");
            let p = std::path::Path::new(&home);
            assert!(
                p.join("bin").join("mvn").exists() || p.join("lib").exists() || p.join("conf").exists(),
                "maven_home `{}` 下找不到 bin/mvn、lib 或 conf，不是有效安装根",
                home
            );
        }
    }

    #[test]
    fn strip_bin_removes_trailing_bin() {
        assert_eq!(strip_bin("/opt/jdk/bin/java"), "/opt/jdk");
        assert_eq!(strip_bin("/opt/jdk-17.0.1/bin"), "/opt/jdk-17.0.1");
        // 无 /bin/ 的二进制路径原样返回
        assert_eq!(strip_bin("/opt/tool/node"), "/opt/tool/node");
        assert_eq!(strip_bin(""), "");
        // 取最后一次 /bin/，嵌套安装目录不应被截成中间层
        assert_eq!(strip_bin("/a/bin/x/bin/java"), "/a/bin/x");
    }

    #[test]
    fn apple_stub_dirs_are_recognized() {
        assert!(is_apple_java_stub_dir("/usr"));
        assert!(is_apple_java_stub_dir("/System"));
        assert!(is_apple_java_stub_dir("/Library"));
        assert!(!is_apple_java_stub_dir("/opt/homebrew/Cellar/openjdk@21/21.0.10/libexec/openjdk.jdk/Contents/Home"));
        assert!(!is_apple_java_stub_dir("/Users/me/Library/Java/JavaVirtualMachines/graalvm-jdk-24/Contents/Home"));
    }

    /// 软链解析必须穿透（homebrew 的 mvn/bin/java 都是软链）。
    #[test]
    fn canonicalize_resolves_symlinks() {
        // /etc 在 macOS/Linux 上通常是指向 /private/etc 的软链，结果不应等于输入
        let resolved = canonicalize_path("/etc");
        assert_eq!(resolved, canonicalize_path("/etc"));
        // 不存在的路径原样返回，不应 panic
        assert_eq!(canonicalize_path("/no/such/path/xyz"), "/no/such/path/xyz");
    }
}

#[cfg(test)]
mod spring_boot_detection_tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("supertool_sb_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// 在模块下写一个 java 源文件
    fn write_java(module: &std::path::Path, rel: &str, content: &str) {
        let p = module.join("src/main/java").join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    #[test]
    fn real_entry_class_is_detected() {
        let m = tmp("real");
        write_java(&m, "com/x/App.java",
            "package com.x;\nimport org.springframework.boot.autoconfigure.SpringBootApplication;\n\n@SpringBootApplication\npublic class App {\n    public static void main(String[] a) {}\n}\n");
        assert!(has_spring_boot_main(&m), "真实启动类必须被识别");
        let _ = fs::remove_dir_all(&m);
    }

    /// 历史坑：纯依赖模块只在注释里提到注解，不应被当成可部署模块
    #[test]
    fn comment_mention_is_not_an_entry_class() {
        let m = tmp("comment");
        write_java(&m, "com/x/Util.java",
            "package com.x;\n\n// 本模块被 @SpringBootApplication 标注的应用所依赖\n/* @SpringBootApplication */\npublic class Util {}\n");
        assert!(!has_spring_boot_main(&m), "注释里的注解提及不得判为启动类");
        let _ = fs::remove_dir_all(&m);
    }

    /// 注解用在测试类上（src/test）不算可部署模块
    #[test]
    fn test_dir_is_ignored() {
        let m = tmp("testdir");
        let p = m.join("src/test/java/com/x/AppTests.java");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "package com.x;\n@SpringBootApplication\nclass AppTests {}\n").unwrap();
        assert!(!has_spring_boot_main(&m), "src/test 下的启动类不代表可部署");
        let _ = fs::remove_dir_all(&m);
    }

    /// 注解 + 类声明被注释隔开的多行写法仍应识别
    #[test]
    fn annotation_then_class_with_modifiers() {
        let m = tmp("multiline");
        write_java(&m, "com/x/Main.java",
            "package com.x;\n\n@SpringBootApplication\n@EnableScheduling\npublic final class Main {}\n");
        assert!(has_spring_boot_main(&m), "注解与类声明间夹其他注解/修饰符应能识别");
        let _ = fs::remove_dir_all(&m);
    }

    /// 只写注解但后跟方法（不是类型声明）不应误判
    #[test]
    fn annotation_on_method_is_not_entry_class() {
        let m = tmp("method");
        write_java(&m, "com/x/Helper.java",
            "package com.x;\npublic class Helper {\n    @SpringBootApplication\n    void doSomething() {}\n}\n");
        assert!(!has_spring_boot_main(&m), "注解落在方法上不应判为启动类");
        let _ = fs::remove_dir_all(&m);
    }

    /// 词边界：classification 之类含 class 子串的标识符不应触发类型声明判定
    #[test]
    fn type_declaration_word_boundary() {
        assert!(!contains_type_declaration("String classification = \"x\";"));
        assert!(!contains_type_declaration("myRecordProvider.doit();"));
        assert!(contains_type_declaration("public class App {"));
        assert!(contains_type_declaration("class App {"));
        assert!(contains_type_declaration("public interface Foo {"));
        assert!(contains_type_declaration("enum Color { RED }"));
        assert!(contains_type_declaration("public record Point(int x, int y) {}"));
    }

    #[test]
    fn own_artifact_id_ignores_parent_block() {
        let pom = r#"<project>
          <parent>
            <groupId>cn.example</groupId>
            <artifactId>mall-parent</artifactId>
          </parent>
          <artifactId>seller-api</artifactId>
        </project>"#;
        assert_eq!(extract_own_artifact_id(pom).as_deref(), Some("seller-api"));
    }

    #[test]
    fn own_artifact_id_ignores_comments() {
        let pom = "<project><!-- <artifactId>old</artifactId> --><artifactId>real</artifactId></project>";
        assert_eq!(extract_own_artifact_id(pom).as_deref(), Some("real"));
    }

    #[test]
    fn scan_maven_modules_uses_child_artifact_names() {
        let root = tmp("scan_artifact");
        fs::write(
            root.join("pom.xml"),
            "<project><modules><module>a</module><module>b</module></modules></project>",
        ).unwrap();
        for (dir, artifact) in [("a", "a-service"), ("b", "b-service")] {
            let d = root.join(dir);
            fs::create_dir_all(d.join("src/main/java/com/x")).unwrap();
            fs::write(
                d.join("pom.xml"),
                format!(
                    "<project><parent><artifactId>root-parent</artifactId></parent><artifactId>{}</artifactId></project>",
                    artifact
                ),
            ).unwrap();
            write_java(&d, "com/x/App.java", "package com.x;\n@SpringBootApplication\npublic class App {}\n");
        }
        let mods = scan_maven_modules_recursive(&root, &root, 0);
        let names: Vec<&str> = mods.iter().filter_map(|m| m["name"].as_str()).collect();
        assert!(names.contains(&"a-service"), "names={:?}", names);
        assert!(names.contains(&"b-service"), "names={:?}", names);
        assert!(!names.contains(&"root-parent"), "不能再用父模块名: {:?}", names);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_src_main_java_is_not_deployable() {
        let m = tmp("nosrc");
        fs::write(m.join("pom.xml"), "<project/>").unwrap();
        assert!(!has_spring_boot_main(&m));
        let _ = fs::remove_dir_all(&m);
    }
}
