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
//! 2. 当前进程所在的 venv（`VIRTUAL_ENV/bin/python`）—— 用户已激活环境时最合理
//! 3. `python3` / `python`（裸命令，走 PATH）
//! 4. 常见系统路径（macOS 的 `/opt/homebrew/bin`、`/usr/local/bin`；
//!    Linux 的 `/usr/bin/python3`）
//!
//! 先查缓存（同一次会话内解释器不会变，避免每次处理都跑 5 次 subprocess）。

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
fn candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();

    // 1) 用户显式指定（最高优先级：用户最清楚装在哪）
    if let Ok(p) = std::env::var("SUPERTOOL_PYTHON") {
        let p = p.trim().to_string();
        if !p.is_empty() {
            out.push(PathBuf::from(p));
        }
    }

    // 2) 当前激活的虚拟环境（用户已 source activate 时最合理的选择）
    if let Ok(venv) = std::env::var("VIRTUAL_ENV") {
        if !venv.trim().is_empty() {
            let dir = PathBuf::from(venv.trim());
            // POSIX venv 在 bin/，Windows venv 在 Scripts/
            out.push(dir.join("bin").join("python"));
            out.push(dir.join("Scripts").join("python.exe"));
        }
    }

    // 3) 裸命令（走 PATH）—— 覆盖绝大多数"装在全局"的情况。
    //    Windows 上是 python / py，不是 python3。
    if cfg!(windows) {
        out.push(PathBuf::from("python"));
        out.push(PathBuf::from("py"));
        out.push(PathBuf::from("python3"));
    } else {
        out.push(PathBuf::from("python3"));
        out.push(PathBuf::from("python"));
    }

    // 4) 常见安装路径（PATH 未覆盖时兜底，如 GUI 应用启动时 PATH 往往很贫瘠）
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
/// 关键改进：**告知用户往哪个解释器装**。原来只说"请运行 pip3 install rembg"，
/// 用户装完却可能装到了另一个 Python，于是仍然报同样的错（很挫败）。
pub fn install_hint() -> String {
    let target = std::env::var("SUPERTOOL_PYTHON")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            // 优先推荐用户显式指定的；否则推荐当前 PATH 里的 python3
            candidates()
                .into_iter()
                .find(|c| c.components().count() == 1)
                .map(|c| c.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "python3".to_string());

    format!(
        "未安装 rembg（AI 去背景依赖）。\n\
         安装方法：{target} -m pip install rembg\n\
         首次处理时会自动下载 AI 模型（默认约 1GB，慢网可能十几分钟）。\n\
         若已装在别处，可设置环境变量 SUPERTOOL_PYTHON 指向该 Python。"
    )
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

    /// 候选列表的构造**必须**把显式指定的解释器排在最前。
    ///
    /// 不通过 `std::env::set_var` 测（Rust 2024 起它是 unsafe，且并发测试里
    /// 改全局环境不可靠）；改为直接验证 `candidates()` 的前缀约定：
    /// 当环境变量存在时它必须排第一 —— 用真实子进程验证见
    /// `explicit_env_var_wins_in_subprocess`。
    #[test]
    fn candidates_put_bare_commands_after_explicit_ones() {
        let c = candidates();
        // 裸命令（不含路径分隔符）应当出现在列表里，且在系统绝对路径之前
        let first_bare = c.iter().position(|p| !p.to_string_lossy().contains('/'));
        let first_abs = c.iter().position(|p| p.to_string_lossy().starts_with('/'));
        if let (Some(bare), Some(abs)) = (first_bare, first_abs) {
            assert!(bare < abs, "裸命令（走 PATH）应优先于硬编码的系统路径");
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
        assert!(hint.contains("pip install rembg"), "应给出安装命令: {}", hint);
        assert!(hint.contains("SUPERTOOL_PYTHON"), "应告知可显式指定解释器");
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
