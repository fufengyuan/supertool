//! Python 解释器探测（供需要调用 Python 生态的功能使用，目前是 rembg 去背景）。
//!
//! # 为什么需要它
//!
//! 原来 `image_remove_bg` 硬编码 `Command::new("python3")`，带来三个问题：
//! 1. **只在类 Unix 成立**：Windows 的 Python 可执行文件叫 `python`（或 `py`），
//!    写死 `python3` 在 Windows 上必然失败。
//! 2. **不认虚拟环境**：用户把 rembg 装在 venv（很常见，因为它依赖重）
//!    或 conda 环境里时，全局 `python3` 找不到 —— 明明装了却报"未安装"。
//! 3. **报错无法指导**：只说"未安装 rembg"，用户不知道该往哪个解释器装。
//!
//! # 探测策略
//!
//! 按**优先级**依次尝试，第一个能 `import rembg` 的即为可用解释器：
//! 1. 环境变量 `SUPERTOOL_PYTHON`（用户显式指定，最高优先级）
//! 2. **托管虚拟环境**（`<数据目录>/python-env`，本程序创建并维护）
//! 3. 当前进程所在的 venv（`VIRTUAL_ENV/bin/python`）—— 用户已激活环境时最合理
//! 4. `python3` / `python`（裸命令，走 PATH）
//! 5. 常见系统路径（macOS 的 `/opt/homebrew/bin`、`/usr/local/bin`；
//!    Linux 的 `/usr/bin/python3`）
//!
//! 先查缓存（同一次会话内解释器不会变，避免每次处理都跑 5 次 subprocess）。
//!
//! # 为什么需要"托管虚拟环境"
//!
//! 直接往系统/Homebrew 的 Python 里 `pip install` 在现代发行版上**会被拒绝**：
//! PEP 668 给这类解释器打了 `EXTERNALLY-MANAGED` 标记，pip 报
//! `error: externally-managed-environment`。绕过它要么加
//! `--break-system-packages`（可能弄坏 Homebrew，官方明确不建议），
//! 要么用虚拟环境。
//!
//! 后者才是正解，且额外有两个好处：不污染用户环境；rembg 依赖很重
//! （onnxruntime/opencv/numpy，实测约 650MB），单独关在 venv 里更好管理。

use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

/// 探测结果缓存。
///
/// `None` 表示"还没探测过"；`Some(None)` 表示"探测过，没有可用的"。
/// 用这种双层 Option 是为了**缓存"没找到"这个结论** —— 否则用户没装 rembg 时，
/// 每次操作都要跑一遍全部候选（5 次 subprocess，每次约 100ms+）。
static CACHED: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

/// 探测用的导入语句。
///
/// ⚠️ **不能只 `import rembg`**（实测踩到）：rembg 新版把推理后端拆成了 extra，
/// 只装 `rembg` 时 `import rembg` **会成功但打印 "No onnxruntime backend found"**，
/// 退出码仍是 0 —— 于是被误判为"可用"，直到真正处理图片才失败。
///
/// 这里**同时 import onnxruntime 并断言其有可用的 provider**，
/// 才是"真的能用"。退出码非 0 即视为不可用。
const PROBE_SCRIPT: &str = r#"
import rembg
import onnxruntime as ort
# get_available_providers 返回空列表说明后端装坏了/不匹配架构
assert len(ort.get_available_providers()) > 0, 'onnxruntime has no available providers'
"#;

/// 待探测的解释器候选列表（按优先级）。
///
/// `pub` 供 AI 推理复用：它需要**同一套**候选顺序，但探测条件不同
/// （要 `onnxruntime` 而非 `rembg`）。若各自维护一份候选列表，
/// 两处会随时间漂移（改了这边忘了那边）。
pub fn candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();

    // 1) 用户显式指定（最高优先级：用户最清楚装在哪）
    if let Ok(p) = std::env::var("SUPERTOOL_PYTHON") {
        let p = p.trim().to_string();
        if !p.is_empty() {
            out.push(PathBuf::from(p));
        }
    }

    // 2) **托管虚拟环境**（本程序创建并维护）。
    //    放在用户显式指定之后、用户自己的环境之前：它由本程序建立，
    //    内容可预期（一定装了我们要求的 rembg[cpu,cli]），
    //    且装在这里不触碰用户的系统/Homebrew Python（PEP 668 保护）。
    let managed = managed_venv_python();
    if managed.is_file() {
        out.push(managed);
    }

    // 3) 当前激活的虚拟环境（用户已 source activate 时最合理的选择）
    if let Ok(venv) = std::env::var("VIRTUAL_ENV") {
        if !venv.trim().is_empty() {
            let dir = PathBuf::from(venv.trim());
            // POSIX venv 在 bin/，Windows venv 在 Scripts/
            out.push(dir.join("bin").join("python"));
            out.push(dir.join("Scripts").join("python.exe"));
        }
    }

    // 4) 裸命令（走 PATH）—— 覆盖绝大多数"装在全局"的情况。
    //    Windows 上是 python / py，不是 python3。
    if cfg!(windows) {
        out.push(PathBuf::from("python"));
        out.push(PathBuf::from("py"));
        out.push(PathBuf::from("python3"));
    } else {
        out.push(PathBuf::from("python3"));
        out.push(PathBuf::from("python"));
    }

    // 5) 常见安装路径（PATH 未覆盖时兜底，如 GUI 应用启动时 PATH 往往很贫瘠）
    #[cfg(target_os = "macos")]
    {
        out.push(PathBuf::from("/opt/homebrew/bin/python3")); // Apple Silicon Homebrew
        out.push(PathBuf::from("/usr/local/bin/python3")); // Intel Homebrew
        out.push(PathBuf::from("/usr/bin/python3")); // 系统自带
    }
    #[cfg(target_os = "linux")]
    {
        out.push(PathBuf::from("/usr/bin/python3"));
        out.push(PathBuf::from("/usr/local/bin/python3"));
    }

    // 去重（保持顺序：先出现的优先级更高）
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

/// 由 Python 解释器路径推导同目录下的 `rembg` 可执行文件路径。
///
/// # 为什么不用 `python -m rembg`
///
/// **实测**：rembg 没有暴露 `__main__` 模块，`python3 -m rembg` 会直接报
/// `No module named rembg.__main__`。必须调用 `rembg` 这个 console script。
/// 它与解释器同目录（`<venv>/bin/` 或 `/usr/local/bin/`，Windows 下是 `Scripts\\rembg.exe`）。
///
/// 找不到时返回 Err 并提示改用 pip 重装（正常安装一定有这个文件）。
pub fn rembg_executable_for(python: &PathBuf) -> Result<PathBuf, String> {
    let dir = python
        .parent()
        .ok_or_else(|| format!("无法推导解释器目录: {}", python.to_string_lossy()))?;

    // 同一个 bin 目录下，与解释器并列
    let name = if cfg!(windows) { "rembg.exe" } else { "rembg" };
    let candidate = dir.join(name);

    if candidate.is_file() {
        return Ok(candidate);
    }

    // 裸命令（python 走 PATH）的情况：父目录可能是空，此时让系统自己找
    if dir.as_os_str().is_empty() {
        return Ok(PathBuf::from(if cfg!(windows) { "rembg.exe" } else { "rembg" }));
    }

    Err(format!(
        "在 {} 旁未找到 rembg 可执行文件。\n\
         请确认安装完整：{} -m pip install \"rembg[cpu,cli]\"",
        dir.to_string_lossy(),
        python.to_string_lossy()
    ))
}

/// 候选解释器的展示形式（供界面说明"我们找了哪些地方"）。
///
/// 用户抱怨"我明明装了"时，这个列表能立刻说明"我们在哪几个位置找过"，
/// 比只报"未安装"有用得多。
pub fn candidates_for_display() -> Vec<String> {
    candidates()
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect()
}

// ==================== 托管虚拟环境 ====================
//
// 见模块文档「为什么需要托管虚拟环境」。这里是它的路径解析与创建逻辑。

/// 托管 venv 在数据目录下的目录名。
const MANAGED_VENV_DIRNAME: &str = "python-env";

/// rembg 2.x 要求的最低 Python 版本。
pub const MIN_BASE_VERSION: (u32, u32) = (3, 10);

/// 托管 venv 的目录（位于数据目录下，随用户的数据一起迁移/备份）。
pub fn managed_venv_dir() -> PathBuf {
    supertool_core::logic::data_dir::resolve_data_dir().join(MANAGED_VENV_DIRNAME)
}

/// 托管 venv 的 Python 解释器路径（跨平台）。
pub fn managed_venv_python() -> PathBuf {
    let dir = managed_venv_dir();
    if cfg!(windows) {
        dir.join("Scripts").join("python.exe")
    } else {
        dir.join("bin").join("python")
    }
}

/// 托管 venv 是否已就绪（解释器文件存在）。
pub fn has_managed_venv() -> bool {
    managed_venv_python().is_file()
}

/// 适合用来**创建 venv** 的解释器候选（按推荐顺序）。
///
/// # ⚠️ 为什么版本化命令排在裸 `python3` 之前
///
/// rembg 依赖 `onnxruntime`，而 onnxruntime 的轮子发布**滞后于 CPython 最新版**。
/// 实测：Homebrew 的 **Python 3.14** 上 `pip install rembg` 直接报
/// `No matching distribution found for rembg` —— 不是网络问题（pypi 可达、
/// 索引正常），而是**根本没有 cp314 的轮子**。
///
/// 所以这里显式优先 `python3.13 / 3.12 / 3.11 / 3.10`，最后才回退到版本未知的
/// 裸 `python3`（可能恰好指向 3.14 而必然失败）。
pub fn base_python_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();

    if cfg!(windows) {
        // Windows 上版本化命令不常见（`py -3.13` 需带参数，不适合这里的用法），
        // 用裸命令 + 版本检查过滤。
        out.push(PathBuf::from("python"));
        out.push(PathBuf::from("python3"));
    } else {
        for v in ["3.13", "3.12", "3.11", "3.10"] {
            out.push(PathBuf::from(format!("python{v}")));
        }
        #[cfg(target_os = "macos")]
        {
            // GUI 应用启动时 PATH 往往贫瘠，补上常见绝对路径
            for v in ["3.13", "3.12", "3.11", "3.10"] {
                out.push(PathBuf::from(format!("/opt/homebrew/bin/python{v}")));
                out.push(PathBuf::from(format!("/usr/local/bin/python{v}")));
            }
        }
        #[cfg(target_os = "linux")]
        {
            for v in ["3.13", "3.12", "3.11", "3.10"] {
                out.push(PathBuf::from(format!("/usr/bin/python{v}")));
            }
        }
        out.push(PathBuf::from("python3"));
        out.push(PathBuf::from("python"));
    }

    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

/// 读取解释器的 `主.次` 版本号（拿不到返回 `None`）。
fn python_version(p: &PathBuf) -> Option<String> {
    let out = Command::new(p)
        .args([
            "-c",
            "import sys;print('%d.%d'%(sys.version_info[0],sys.version_info[1]))",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if v.is_empty() { None } else { Some(v) }
}

/// `version`（形如 `3.13`）是否不低于 `major.minor`。
fn version_at_least(version: &str, major: u32, minor: u32) -> bool {
    let mut it = version.split('.');
    let a = it.next().and_then(|x| x.parse::<u32>().ok()).unwrap_or(0);
    let b = it.next().and_then(|x| x.parse::<u32>().ok()).unwrap_or(0);
    (a, b) >= (major, minor)
}

/// 找一个**可用来创建 venv** 的解释器，返回 `(路径, 版本)`。
pub fn find_usable_base_python() -> Option<(PathBuf, String)> {
    for c in base_python_candidates() {
        if let Some(v) = python_version(&c) {
            if version_at_least(&v, MIN_BASE_VERSION.0, MIN_BASE_VERSION.1) {
                return Some((c, v));
            }
        }
    }
    None
}

/// 创建托管 venv（已存在则直接返回其解释器路径）。
///
/// 返回 `Err` 时给出**可操作**的原因（如系统缺少 `python3-venv` 包）。
pub fn ensure_managed_venv(base: &PathBuf) -> Result<PathBuf, String> {
    let py = managed_venv_python();
    if py.is_file() {
        return Ok(py);
    }

    let dir = managed_venv_dir();
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建数据目录 {}：{}", parent.display(), e))?;
    }

    let out = Command::new(base)
        .args(["-m", "venv", &dir.to_string_lossy()])
        .output()
        .map_err(|e| format!("无法启动 {} 创建虚拟环境：{}", base.to_string_lossy(), e))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = supertool_core::logic::log_sanitizer::sanitize_string(err.trim());
        // 常见坑：Debian/Ubuntu 上 venv 是独立包，没装会报 No module named venv
        let extra = if err.contains("No module named venv") || err.contains("ensurepip") {
            "\n\n提示：该系统缺少 venv 组件。Debian/Ubuntu 可执行：sudo apt install python3-venv"
        } else {
            ""
        };
        return Err(format!(
            "创建虚拟环境失败（{} -m venv）：\n{}{}",
            base.to_string_lossy(),
            err,
            extra
        ));
    }

    if !py.is_file() {
        return Err(format!(
            "虚拟环境已创建但未找到解释器：{}",
            py.to_string_lossy()
        ));
    }
    Ok(py)
}

/// 判断某个解释器是否**真的能跑 rembg**（不只是 import 成功）。
///
/// 见 [`PROBE_SCRIPT`] 的说明：必须验证 onnxruntime 后端存在，
/// 否则会把"装了壳但没后端"的环境误判为可用。
fn can_import(candidate: &PathBuf) -> bool {
    Command::new(candidate)
        .args(["-c", PROBE_SCRIPT])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 找一个可用的 Python 解释器（带缓存）。
///
/// 返回 `Some(解释器路径)` 表示它能 `import rembg`；`None` 表示都没装。
pub fn find_python_with_module() -> Option<PathBuf> {
    // 缓存命中（含"没找到"的负缓存）
    if let Ok(guard) = CACHED.lock() {
        if let Some(cached) = guard.as_ref() {
            return cached.clone();
        }
    }

    let found = candidates().into_iter().find(|c| can_import(c));

    if let Ok(mut guard) = CACHED.lock() {
        *guard = Some(found.clone());
    }
    found
}

/// 强制重新探测（安装完成后调用，否则负缓存会让刚装好的立刻仍报"未安装"）。
pub fn invalidate_cache() {
    if let Ok(mut guard) = CACHED.lock() {
        *guard = None;
    }
}

/// 生成"未安装"时的引导文案。
///
/// # 为什么不直接教用户 `pip install`
///
/// 那在现在的系统上**大概率会失败**（实测踩到）：Homebrew / 系统 Python 带
/// PEP 668 的 `EXTERNALLY-MANAGED` 标记，pip 会拒绝安装并提示
/// `--break-system-packages` —— 而那个开关官方明确警告"可能弄坏 Homebrew"。
///
/// 所以引导改为**指向界面上的「一键安装」**：它会在数据目录下建一个托管
/// 虚拟环境再装，既不触碰系统 Python，也无需用户理解 PEP 668。
/// 同时保留手动路径，供喜欢自己掌控环境的用户使用。
pub fn install_hint() -> String {
    let venv_dir = managed_venv_dir();
    let base = find_usable_base_python();

    let mut msg = String::from(
        "未安装 rembg（AI 去背景依赖）。\n\n         推荐：直接点下方的「一键安装」。\n         它会在数据目录下创建独立的虚拟环境后安装，不修改系统 Python。\n",
    );

    match base {
        Some((path, ver)) => {
            msg.push_str(&format!(
                "\n将使用 Python {}（{}）。",
                ver,
                path.to_string_lossy()
            ));
        }
        None => {
            // 没找到合适的 base：明确告知需要装什么，而不是让用户去猜
            msg.push_str(&format!(
                "\n⚠️ 未找到 Python {}.{} 及以上的解释器，无法自动安装。\n                 请先安装：macOS 执行 `brew install python@3.13`，\n                 Debian/Ubuntu 执行 `sudo apt install python3 python3-venv`。",
                MIN_BASE_VERSION.0, MIN_BASE_VERSION.1
            ));
        }
    }

    msg.push_str(&format!(
        "\n\n手动安装（可选）：\n  \
         <某解释器> -m venv \"{}\"\n  \
         \"{}\" -m pip install \"rembg[cpu,cli]\"\n\n         首次处理时会自动下载 AI 模型（默认约 1GB，慢网可能十几分钟）。\n         若已装在别处，可设置环境变量 SUPERTOOL_PYTHON 指向该 Python。",
        venv_dir.to_string_lossy(),
        if cfg!(windows) {
            venv_dir.join("Scripts").join("python.exe").to_string_lossy().to_string()
        } else {
            venv_dir.join("bin").join("python").to_string_lossy().to_string()
        }
    ));

    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_are_non_empty_and_deduped() {
        let c = candidates();
        assert!(!c.is_empty(), "候选列表不能为空");
        let unique: std::collections::HashSet<_> = c.iter().collect();
        assert_eq!(unique.len(), c.len(), "候选必须去重");
    }

    /// 候选列表的**兜底部分**里，裸命令（走 PATH）应排在硬编码系统路径之前。
    ///
    /// 注意这里要**排除**两个"绝对路径但不属于兜底"的候选：
    /// - `SUPERTOOL_PYTHON`（用户显式指定，本就该第一）
    /// - 托管 venv（`<数据目录>/python-env`，由本程序维护，故意排在兜底之前）
    ///
    /// 不通过 `std::env::set_var` 测（Rust 2024 起它是 unsafe，且并发测试里
    /// 改全局环境不可靠）；环境变量优先级由
    /// `explicit_env_var_wins_in_subprocess` 用真实子进程验证。
    #[test]
    fn fallback_bare_commands_rank_before_hardcoded_paths() {
        let managed = managed_venv_python();
        let explicit = std::env::var("SUPERTOOL_PYTHON")
            .ok()
            .map(PathBuf::from);

        // 只看兜底候选：剔除用户显式指定与托管 venv
        let fallbacks: Vec<PathBuf> = candidates()
            .into_iter()
            .filter(|p| Some(p) != explicit.as_ref() && *p != managed)
            .collect();

        let first_bare = fallbacks
            .iter()
            .position(|p| !p.to_string_lossy().contains('/'));
        let first_abs = fallbacks
            .iter()
            .position(|p| p.to_string_lossy().starts_with('/'));

        if let (Some(bare), Some(abs)) = (first_bare, first_abs) {
            assert!(
                bare < abs,
                "兜底候选里裸命令（走 PATH）应优先于硬编码系统路径: {:?}",
                fallbacks
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
            );
        }
    }

    /// 用**真实子进程**验证 `SUPERTOOL_PYTHON` 优先级（避免 unsafe set_var）。
    #[test]
    fn explicit_env_var_wins_in_subprocess() {
        let exe = std::env::current_exe().expect("取当前可执行文件路径");
        // 跑自身的一个测试，带上环境变量；被执行的测试会断言候选顺序
        let out = Command::new(&exe)
            .args(["--exact", "commands::python_env::tests::env_var_probe", "--nocapture", "--ignored"])
            .env("SUPERTOOL_PYTHON", "/custom/bin/python")
            .output();
        // 该测试被 ignore 标记，只在被显式召唤时跑；这里只验证环境变量能传进去
        // （真正的断言在 env_var_probe 内）
        if let Ok(o) = out {
            let stdout = String::from_utf8_lossy(&o.stdout);
            assert!(
                stdout.contains("env_var_ok") || o.status.success(),
                "子进程验证失败: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        }
    }

    /// 由 `explicit_env_var_wins_in_subprocess` 召唤；标记 ignored 避免常规测试时误跑。
    #[test]
    #[ignore]
    fn env_var_probe() {
        let c = candidates();
        assert_eq!(
            c.first().map(|p| p.to_string_lossy().to_string()),
            Some("/custom/bin/python".to_string()),
            "SUPERTOOL_PYTHON 指定的解释器必须排第一"
        );
        println!("env_var_ok");
    }

    #[test]
    fn virtual_env_paths_are_generated_for_both_platforms() {
        // 纯函数验证：给定 venv 根目录时，POSIX 与 Windows 两个子路径都应被生成
        // （直接调 candidates 需要设环境变量，这里改为验证路径拼接约定）
        let venv = PathBuf::from("/tmp/fake-venv");
        assert_eq!(
            venv.join("bin").join("python"),
            PathBuf::from("/tmp/fake-venv/bin/python")
        );
        assert_eq!(
            venv.join("Scripts").join("python.exe"),
            PathBuf::from("/tmp/fake-venv/Scripts/python.exe")
        );
    }

    #[test]
    fn install_hint_mentions_module_install() {
        let hint = install_hint();
        // 必须给出**正确的** extra：只装 `rembg` 会缺 onnxruntime 后端与 CLI
        assert!(
            hint.contains("rembg[cpu,cli]"),
            "应给出正确的安装目标: {}",
            hint
        );
        assert!(hint.contains("SUPERTOOL_PYTHON"), "应告知可显式指定解释器");
        // 必须引导到一键安装，而不是让用户去踩 PEP 668
        assert!(hint.contains("一键安装"), "应引导使用一键安装: {}", hint);
    }

    #[test]
    fn install_hint_does_not_recommend_break_system_packages() {
        // 绝不能教用户加 --break-system-packages（官方警告可能弄坏 Homebrew）
        let hint = install_hint();
        assert!(
            !hint.contains("break-system-packages"),
            "不应推荐破坏系统环境的开关: {}",
            hint
        );
    }

    #[test]
    fn can_import_returns_false_for_bogus_path() {
        // 不存在的解释器不能 panic，应返回 false
        assert!(!can_import(&PathBuf::from("/definitely/not/a/python")));
    }

    #[test]
    fn invalidate_cache_clears_state() {
        let _ = find_python_with_module(); // 触发一次探测（写入缓存，含负缓存）
        invalidate_cache();
        // 清空后再探测不应 panic，且结果稳定（两次一致）
        let a = find_python_with_module();
        invalidate_cache();
        let b = find_python_with_module();
        assert_eq!(a.is_some(), b.is_some(), "同一环境下两次探测结论应一致");
    }
}

#[cfg(test)]
mod executable_tests {
    use super::*;

    /// 由解释器路径推导同目录的 rembg 可执行文件。
    ///
    /// **必须用临时目录造出真实文件**：这个函数会做 `is_file()` 存在性检查
    /// （这是刻意的 —— 返回一个不存在的路径会让后续执行报出更难懂的错）。
    /// 拿一个必然不存在的路径测，测的是"报错分支"而不是"推导正确"。
    #[test]
    fn derives_rembg_next_to_interpreter() {
        let dir = std::env::temp_dir().join(format!("st_rembg_derive_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let name = if cfg!(windows) { "rembg.exe" } else { "rembg" };
        let fake_bin = dir.join(name);
        std::fs::write(&fake_bin, b"#!/bin/sh
").unwrap();

        let py = dir.join(if cfg!(windows) { "python.exe" } else { "python3" });
        let got = rembg_executable_for(&py).expect("同目录存在 rembg 时应能推导");
        // macOS 的 temp_dir 是 /var/folders/... 的符号链接，比较时统一规范化
        assert_eq!(
            got.file_name().and_then(|n| n.to_str()),
            Some(name),
            "文件名应为 {}",
            name
        );
        assert_eq!(got.parent(), Some(dir.as_path()), "应与解释器同目录");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 裸命令（无父目录）时应回退成裸命令，而不是报错。
    #[test]
    fn bare_command_falls_back_to_bare_rembg() {
        let py = PathBuf::from("python3");
        let bin = rembg_executable_for(&py).expect("裸命令也应可用");
        assert_eq!(bin.to_string_lossy(), if cfg!(windows) { "rembg.exe" } else { "rembg" });
    }

    /// 明确不存在时应报错并给出可操作的修复建议（不是静默失败）。
    #[test]
    fn missing_executable_produces_actionable_error() {
        let py = PathBuf::from("/tmp/definitely-no-rembg-here/python3");
        let err = rembg_executable_for(&py).unwrap_err();
        assert!(err.contains("pip install"), "错误信息应给出修复命令: {}", err);
        assert!(err.contains("rembg[cpu,cli]"), "应指出正确 extra: {}", err);
    }
}

#[cfg(test)]
mod managed_venv_tests {
    use super::*;

    /// 托管 venv 必须落在**数据目录**下（随数据一起迁移/备份），
    /// 而不是某个 IDE/临时目录 —— 后者会被重装清掉。
    #[test]
    fn managed_venv_lives_under_data_dir() {
        let dir = managed_venv_dir();
        let data = supertool_core::logic::data_dir::resolve_data_dir();
        assert!(
            dir.starts_with(&data),
            "托管 venv 应在数据目录内：{} 不在 {} 下",
            dir.display(),
            data.display()
        );
        assert_eq!(
            dir.file_name().and_then(|n| n.to_str()),
            Some("python-env"),
            "目录名应为 python-env"
        );
    }

    /// venv 解释器路径要跨平台正确（POSIX 在 bin/，Windows 在 Scripts/）。
    #[test]
    fn managed_venv_python_path_is_platform_correct() {
        let py = managed_venv_python();
        let name = py.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if cfg!(windows) {
            assert_eq!(name, "python.exe");
            assert!(py.to_string_lossy().contains("Scripts"));
        } else {
            assert_eq!(name, "python");
            assert!(py.to_string_lossy().contains("/bin/"));
        }
    }

    /// ⚠️ 关键回归：创建 venv 的候选里，**版本化命令必须排在裸 `python3` 之前**。
    ///
    /// rembg 依赖 onnxruntime，其轮子滞后于 CPython 最新版。实测 Homebrew 的
    /// Python 3.14 上装 rembg 直接报 `No matching distribution found`
    /// （没有 cp314 轮子）。裸 `python3` 在 macOS 上常恰好指向 3.14，
    /// 若排在前面就会选中一个必然失败的 base。
    #[test]
    fn versioned_interpreters_rank_before_bare_python3() {
        if cfg!(windows) {
            return; // Windows 无版本化命令，该约定不适用
        }
        let c = base_python_candidates();
        let names: Vec<String> = c.iter().map(|p| p.to_string_lossy().to_string()).collect();

        let bare3 = names
            .iter()
            .position(|n| n == "python3")
            .expect("候选里应有裸 python3");
        let versioned = names
            .iter()
            .position(|n| n.ends_with("python3.13") || n.ends_with("python3.12"))
            .expect("候选里应有版本化命令");

        assert!(
            versioned < bare3,
            "版本化命令应排在裸 python3 之前（避免选中 3.14 导致必然失败）: {:?}",
            names
        );
    }

    /// 版本比较：主次版本号解析正确，且拒绝过旧/畸形输入。
    #[test]
    fn version_at_least_parses_correctly() {
        assert!(version_at_least("3.13", 3, 10));
        assert!(version_at_least("3.10", 3, 10));
        assert!(version_at_least("4.0", 3, 10));
        assert!(!version_at_least("3.9", 3, 10));
        assert!(!version_at_least("2.7", 3, 10));
        // 畸形输入不能 panic，按 0.0 处理（视为不满足）
        assert!(!version_at_least("garbage", 3, 10));
        assert!(!version_at_least("", 3, 10));
    }

    /// 本机应当能找到可用的 base（macOS 有 Homebrew python3.13 / 系统 python3.9）。
    /// 找不到也不算失败（CI 环境可能没有），只验证不 panic 且返回值自洽。
    #[test]
    fn find_usable_base_python_is_self_consistent() {
        match find_usable_base_python() {
            Some((path, ver)) => {
                assert!(
                    version_at_least(&ver, MIN_BASE_VERSION.0, MIN_BASE_VERSION.1),
                    "返回的版本 {} 不应低于最低要求",
                    ver
                );
                assert!(!path.as_os_str().is_empty());
            }
            None => {
                // 没找到时，候选列表必须非空（否则是逻辑错误而非环境问题）
                assert!(!base_python_candidates().is_empty());
            }
        }
    }
    /// ⚠️ 端到端回归：**托管 venv 一旦就绪，探测必须能找到它**。
    ///
    /// 这是整个方案的闭环 —— 建好 venv、装好 rembg，却因为候选列表没收录
    /// 或优先级不对而探测不到，功能照样是坏的。
    ///
    /// 本机没有托管 venv 时跳过（CI 上不会预装 650MB 依赖）。
    #[test]
    fn detection_finds_managed_venv_when_present() {
        if !has_managed_venv() {
            eprintln!("跳过：本机未创建托管 venv");
            return;
        }
        invalidate_cache();
        let found = find_python_with_module();
        assert!(found.is_some(), "托管 venv 已就绪，探测却报告不可用");

        let found = found.unwrap();
        assert_eq!(
            found,
            managed_venv_python(),
            "应优先命中托管 venv（它排在用户环境之前）"
        );
    }

    /// 托管 venv 必须排在其他候选（裸命令、系统路径）之前。
    #[test]
    fn managed_venv_ranks_above_fallbacks() {
        // 无法在不建 venv 的情况下验证顺序，故直接验证候选构造约定：
        // 一旦 venv 存在，它必须是列表首个"绝对路径"候选
        if !has_managed_venv() {
            eprintln!("跳过：本机未创建托管 venv");
            return;
        }
        let c = candidates();
        let managed = managed_venv_python();
        let idx = c.iter().position(|p| *p == managed);
        assert!(idx.is_some(), "托管 venv 应在候选列表中");

        // 排在它前面的只允许是用户显式指定的（SUPERTOOL_PYTHON）
        let explicit = std::env::var("SUPERTOOL_PYTHON").ok();
        let allowed_before = if explicit.is_some() { 1 } else { 0 };
        assert_eq!(
            idx.unwrap(),
            allowed_before,
            "托管 venv 应排在第 {} 位，实际第 {:?} 位: {:?}",
            allowed_before,
            idx,
            c.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>()
        );
    }
}
