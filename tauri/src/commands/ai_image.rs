//! AI 图像推理命令（D 档：涂抹抠图 SAM / 智能消除 LaMa）。
//!
//! # 分工：Rust 管进程，Python 管推理
//!
//! onnxruntime 没有稳定的 Rust 绑定，模型生态（导出格式、预处理约定）也全在
//! Python 侧。所以这里只做四件事，与已有的 rembg 链路完全一致：
//! 1. 探测可用的 Python 解释器（复用 [`crate::commands::python_env`]）
//! 2. 把推理脚本写到临时文件并 spawn（脚本用 `include_str!` 内嵌，见下）
//! 3. 读 stderr 解析阶段、推给前端（`ai-progress` 事件）
//! 4. 超时 / 取消
//!
//! # 为什么脚本用 include_str! 内嵌而不是打包成资源文件
//!
//! `tauri.conf.json` 的 `resources` 已经有两个条目（stool 二进制 + skills），
//! 再加一项要同步改打包脚本与各平台的路径推导。而脚本只有 ~15KB，
//! **内嵌进二进制**最简单：没有"文件没打进去"的运行时风险，也不需要
//! `resource_dir()` 的平台差异处理。每次调用写一份到临时目录即可。
//!
//! # 模型目录约定
//!
//! 模型放在 `<数据目录>/ai-models`，通过环境变量 `SUPERTOOL_AI_MODELS_DIR`
//! 传给脚本（脚本侧 `models_dir()` 优先读它）。这样两边路径只有一个来源。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::Emitter as _;

/// 内嵌的推理脚本。改脚本后**必须重新编译**才会生效（这是内嵌的代价）。
const AI_SCRIPT: &str = include_str!("../../resources/ai/ai_infer.py");

/// 单个 AI 任务的超时（秒）。
///
/// 首次调用要下载模型：SAM 11MB 很快，LaMa 198MB 实测约 1 分钟，
/// 但慢网可能十几分钟 —— 留 30 分钟余量。下载完成后推理只要几秒。
const AI_TIMEOUT_SECS: u64 = 30 * 60;

/// 模型清单（与 Python 侧 `MODELS` 的 key 对应）。
/// 可下载模型/模型组白名单。face* 是换脸组：按用户所选换脸网络展开下载
/// （face=inswapper / face-hyperswap=1c / face-hyperswap_1a=1a），不白下别的网络。
pub const AI_MODELS: [&str; 5] = ["sam", "lama", "face", "face-hyperswap", "face-hyperswap_1a"];

/// 模型存放目录（与脚本侧约定一致）。
fn models_dir() -> PathBuf {
    supertool_core::logic::data_dir::resolve_data_dir().join("ai-models")
}

/// 把内嵌脚本写到临时文件，返回其路径。
///
/// 用固定文件名（按进程 id 区分）避免并发时互相覆盖；内容变了要重写，
/// 否则开发期改了脚本却跑的是旧版（内嵌已经保证了内容与二进制一致，
/// 这里只需保证**本次进程内**写的是最新内容）。
fn ensure_script() -> Result<PathBuf, String> {
    let dir = supertool_core::logic::data_dir::tmp_dir().join("ai");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建脚本目录失败: {}", e))?;
    let path = dir.join(format!("ai_infer_{}.py", std::process::id()));

    // 已存在且内容一致就跳过写盘（省一次 IO，也避免无谓的时间戳变化）
    if let Ok(existing) = std::fs::read_to_string(&path) {
        if existing == AI_SCRIPT {
            return Ok(path);
        }
    }
    std::fs::write(&path, AI_SCRIPT).map_err(|e| format!("写入推理脚本失败: {}", e))?;
    Ok(path)
}

/// 解析脚本 stderr 的一行，取出 `[phase] message` 中的阶段。
///
/// 脚本的进度格式是约定的 `[phase] message`。识别不出就返回 `None`
/// （**不要编造阶段**，否则前端会显示误导性的状态）。
fn parse_phase(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if !t.starts_with('[') {
        return None;
    }
    let end = t.find(']')?;
    let phase = &t[1..end];
    let msg = t[end + 1..].trim();
    // 只认已知阶段：Python 的 traceback 也可能带方括号，不能盲目透传
    match phase {
        "downloading" | "extracting" | "model-ready" | "encoding" | "decoding"
        | "inpainting" | "done" | "error" => Some((phase, msg)),
        _ => None,
    }
}

/// 前端展示用的模型状态。
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModelInfo {
    pub label: String,
    pub ready: bool,
    pub size_mb: f64,
    pub download_mb: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub models_dir: String,
    pub models: std::collections::HashMap<String, AiModelInfo>,
    /// onnxruntime 是否可用（解释器装了但缺后端时会为 false）
    pub runtime: bool,
}

/// 探测可用于 AI 推理的 Python 解释器。
///
/// 复用 `python_env::candidates()`（与 rembg 同一套优先级），但**探测条件不同**：
/// rembg 要 `import rembg`，这里只要 `onnxruntime` + `PIL` + `numpy`。
/// 所以不能直接用 `find_python_with_module`（它带负缓存，且检查的是 rembg）。
fn find_ai_python() -> Option<PathBuf> {
    use std::process::Command;
    const PROBE: &str = "import onnxruntime, numpy, PIL; \
                         import onnxruntime as o; \
                         assert o.get_available_providers(), 'no provider'";
    find_probe(PROBE)
}

/// 换脸额外依赖 scikit-image（相似变换对齐）与 onnx（读 emap）。
/// 单独探测是为了给出精准提示：装了 onnxruntime 但缺 scikit-image 时，
/// 用户该看到的是"补装 scikit-image"，而不是笼统的"环境不可用"。
fn find_ai_python_face() -> Option<PathBuf> {
    const PROBE: &str = "import onnxruntime, numpy, PIL, skimage.transform, onnx";
    find_probe(PROBE)
}

fn find_probe(probe: &str) -> Option<PathBuf> {
    use std::process::Command;
    crate::commands::python_env::candidates()
        .into_iter()
        .find(|c| {
            Command::new(c)
                .args(["-c", probe])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
}

/// 运行脚本并收集 stdout（用于 status：脚本打印一行 JSON）。
fn run_script_capture(python: &PathBuf, script: &PathBuf, args: &[String]) -> Result<String, String> {
    let out = std::process::Command::new(python)
        .arg(script)
        .args(args)
        .env("SUPERTOOL_AI_MODELS_DIR", models_dir())
        .output()
        .map_err(|e| format!("无法启动推理脚本: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(6).collect();
        return Err(format!(
            "推理脚本执行失败:\n{}",
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// 把 base64 图片数据写到临时文件，返回路径。
///
/// # 为什么传 base64 而不是文件路径
///
/// 编辑器画布上是**当前合成结果**（背景/滤镜/笔迹都叠完了），它可能不对应
/// 磁盘上的任何文件。若只接受路径，前端就得先自己存盘 —— 多一次往返，
/// 且 Web 端（无文件系统）会直接不可用。传 base64 让两边都简单。
fn write_temp_image(b64: &str, prefix: &str) -> Result<PathBuf, String> {
    use base64::Engine as _;
    // 去掉可能存在的 data URL 前缀（前端 canvas.toDataURL 会带）
    let payload = b64.split(',').last().unwrap_or(b64);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.trim())
        .map_err(|e| format!("图片数据解码失败: {}", e))?;
    if bytes.is_empty() {
        return Err("图片数据为空".to_string());
    }

    let dir = supertool_core::logic::data_dir::tmp_dir().join("image");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建临时目录失败: {}", e))?;
    let path = dir.join(format!("{}_{}.png", prefix, uuid::Uuid::new_v4()));
    std::fs::write(&path, &bytes).map_err(|e| format!("写入临时图片失败: {}", e))?;
    Ok(path)
}

/// 新建一个输出路径（同目录，唯一名）。
fn new_output_path(prefix: &str) -> Result<PathBuf, String> {
    let dir = supertool_core::logic::data_dir::tmp_dir().join("image");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建输出目录失败: {}", e))?;
    Ok(dir.join(format!("{}_{}.png", prefix, uuid::Uuid::new_v4())))
}

/// 查询 AI 模型与运行时状态。
///
/// 未装解释器时也返回结构化结果（`runtime: false`），而不是报错 ——
/// 前端要据此给出"一键安装"引导，报错会让界面无法渲染引导。
#[tauri::command(rename_all = "camelCase")]
pub fn ai_image_status() -> Result<AiStatus, String> {
    let python = match find_ai_python() {
        Some(p) => p,
        None => {
            // 没解释器：返回空模型表 + runtime=false，让前端走安装引导
            return Ok(AiStatus {
                models_dir: models_dir().to_string_lossy().to_string(),
                models: std::collections::HashMap::new(),
                runtime: false,
            });
        }
    };
    let script = ensure_script()?;
    let raw = run_script_capture(&python, &script, &["status".to_string()])?;
    serde_json::from_str::<AiStatus>(&raw).map_err(|e| format!("解析状态失败: {}（原文：{}）", e, raw))
}

/// 确保某个模型已下载（幂等；已就绪时立即返回）。
///
/// 会推送 `ai-progress` 事件（阶段：downloading / extracting / model-ready）。
#[tauri::command(rename_all = "camelCase")]
pub async fn ai_model_ensure(app: tauri::AppHandle, model: String) -> Result<(), String> {
    if !AI_MODELS.contains(&model.as_str()) {
        return Err(format!("未知模型: {}", model));
    }
    let python = find_ai_python().ok_or_else(ai_install_hint)?;
    let script = ensure_script()?;
    run_with_progress(&app, &python, &script, vec!["download".into(), model]).await?;
    Ok(())
}

/// SAM 点提示分割：输出蒙版 PNG（白=前景）。
///
/// `points` 是 `(x比例, y比例, label)`，label 1=正样本 / 0=负样本。
/// 用比例而非像素：前端画布尺寸与模型无关，传比例才不用关心缩放。
#[tauri::command(rename_all = "camelCase")]
pub async fn ai_sam_segment(
    app: tauri::AppHandle,
    image_base64: String,
    points: Vec<(f64, f64, i32)>,
) -> Result<String, String> {
    if points.is_empty() {
        return Err("请先在图上点选要抠出的主体".to_string());
    }
    let python = find_ai_python().ok_or_else(ai_install_hint)?;
    let script = ensure_script()?;

    let input = write_temp_image(&image_base64, "ai_sam_in")?;
    let out = new_output_path("ai_mask")?;

    let mut args: Vec<String> = vec![
        "sam".into(),
        input.to_string_lossy().to_string(),
        out.to_string_lossy().to_string(),
    ];
    for (x, y, label) in &points {
        args.push("--point".into());
        args.push(format!("{},{},{}", x, y, label));
    }

    let result = run_with_progress(&app, &python, &script, args).await;
    // 输入临时文件用完即删（输出要留给前端读）
    let _ = std::fs::remove_file(&input);
    result?;

    if !out.is_file() {
        return Err("分割完成但未生成蒙版文件".to_string());
    }
    Ok(out.to_string_lossy().to_string())
}

/// LaMa 局部修复（智能消除 / 扩图）。
///
/// `expand > 0` 时进入扩图模式（四周各扩 expand 比例），此时 `mask_base64` 可留空 ——
/// 外圈会被自动标记为待生成区域。
#[tauri::command(rename_all = "camelCase")]
pub async fn ai_lama_inpaint(
    app: tauri::AppHandle,
    image_base64: String,
    mask_base64: Option<String>,
    expand: Option<f64>,
) -> Result<String, String> {
    let expand = expand.unwrap_or(0.0);
    // 非扩图模式必须有蒙版（否则不知道要修复哪里）
    if expand <= 0.0 && mask_base64.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true) {
        return Err("请先在图上涂抹要消除的区域".to_string());
    }

    let python = find_ai_python().ok_or_else(ai_install_hint)?;
    let script = ensure_script()?;

    let input = write_temp_image(&image_base64, "ai_lama_in")?;
    // 扩图模式脚本不读蒙版，给个占位路径即可（脚本只在 expand=0 时读）
    let mask_path = match mask_base64.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(m) => write_temp_image(m, "ai_lama_mask")?,
        None => input.clone(),
    };
    let out = new_output_path("ai_inpaint")?;

    let mut args: Vec<String> = vec![
        "inpaint".into(),
        input.to_string_lossy().to_string(),
        mask_path.to_string_lossy().to_string(),
        out.to_string_lossy().to_string(),
    ];
    if expand > 0.0 {
        args.push("--expand".into());
        args.push(expand.to_string());
    }

    let result = run_with_progress(&app, &python, &script, args).await;
    let _ = std::fs::remove_file(&input);
    if mask_path != input {
        let _ = std::fs::remove_file(&mask_path);
    }
    result?;

    if !out.is_file() {
        return Err("修复完成但未生成输出文件".to_string());
    }
    Ok(out.to_string_lossy().to_string())
}

/// AI 换脸：把 `source_base64` 里的人脸换到 `target_base64` 的人脸上。
///
/// 源脸是用户另选的一张清晰正脸照（通常不在画布上），目标是编辑器当前画面。
/// 所以这两个参数语义不同：target 是"内容"，source 是"身份"。
///
/// # 许可证提醒
///
/// 依赖的 inswapper / buffalo_l 是 InsightFace 预训练模型，**仅限非商业研究用途**。
/// 前端在入口处已做提示；此处不重复拦截（本项目本身为非商业开源项目）。
///
/// # `restore` 为什么默认关（2026-10-09 两轮实测的结论）
///
/// GFPGAN 修复对换脸结果是**负优化**：它按自己的人脸先验重生成整张脸，
/// 皮肤塑料化、发际线改写、肤色发灰 —— 换脸本身肤色/结构都对，糊一点
/// 也比蜡像强。几何守卫只能拦"五官被掰歪"，拦不住"质感被毁"。
/// 所以后端只认显式传入的开关，模型未下载时静默跳过。
#[tauri::command(rename_all = "camelCase")]
pub async fn ai_face_swap(
    app: tauri::AppHandle,
    target_base64: String,
    source_base64: String,
    restore: Option<bool>,
    // model：inswapper（128 基线）/ hyperswap（1c，256 高画质）/ hyperswap_1a（256 保身份）。
    // 缺省 inswapper —— 老前端不传该参数时行为不变。
    model: Option<String>,
) -> Result<String, String> {
    if source_base64.trim().is_empty() {
        return Err("请先选择一张用于换脸的人脸照片".to_string());
    }
    // 换脸比抠图多依赖 scikit-image / onnx，单独探测以便给出精准提示
    let python = find_ai_python_face().ok_or_else(face_install_hint)?;
    let script = ensure_script()?;

    let target = write_temp_image(&target_base64, "ai_swap_tgt")?;
    let source = write_temp_image(&source_base64, "ai_swap_src")?;
    let out = new_output_path("ai_swap")?;

    let mut args: Vec<String> = vec![
        "swap".into(),
        target.to_string_lossy().to_string(),
        source.to_string_lossy().to_string(),
        out.to_string_lossy().to_string(),
    ];
    if restore.unwrap_or(false) {
        args.push("--restore".into());
    }
    // model 白名单校验放脚本侧（choices），这里只透传合法值
    if let Some(m) = model.as_deref() {
        if matches!(m, "hyperswap" | "hyperswap_1a") {
            args.push("--model".into());
            args.push(m.into());
        }
    }

    let result = run_with_progress(&app, &python, &script, args).await;
    let _ = std::fs::remove_file(&target);
    let _ = std::fs::remove_file(&source);
    result?;

    if !out.is_file() {
        return Err("换脸完成但未生成输出文件".to_string());
    }
    Ok(out.to_string_lossy().to_string())
}

/// 取消当前 AI 任务。
#[tauri::command(rename_all = "camelCase")]
pub fn ai_cancel() -> bool {
    crate::commands::remove_bg_state::cancel_current()
}

/// 跑脚本并推送进度；支持超时与取消。
///
/// 与 `image_remove_bg` 同构：逐行读 stderr、阶段变化才 emit、
/// 用带超时的 `next_line()` 保证能周期性检查取消位。
async fn run_with_progress(
    app: &tauri::AppHandle,
    python: &PathBuf,
    script: &PathBuf,
    args: Vec<String>,
) -> Result<(), String> {
    let cancel = crate::commands::remove_bg_state::register();
    let _guard = crate::commands::remove_bg_state::Guard;

    let emit = |phase: &str, message: &str| {
        let _ = app.emit(
            "ai-progress",
            serde_json::json!({ "phase": phase, "message": message }),
        );
    };

    let mut child = tokio::process::Command::new(python)
        .arg(script)
        .args(&args)
        .env("SUPERTOOL_AI_MODELS_DIR", models_dir())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("无法启动推理脚本（{}）：{}", python.to_string_lossy(), e))?;

    let stderr = child.stderr.take();
    let mut tail: Vec<String> = Vec::new();
    if let Some(stderr) = stderr {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut lines = BufReader::new(stderr).lines();
        let mut last_phase = String::new();
        loop {
            if cancel.is_cancelled() {
                let _ = child.kill().await;
                return Err("已取消".to_string());
            }
            match tokio::time::timeout(std::time::Duration::from_millis(300), lines.next_line()).await
            {
                Ok(Ok(Some(line))) => {
                    if let Some((phase, msg)) = parse_phase(&line) {
                        // 同一阶段只推一次（下载进度会刷很多行）
                        if phase != last_phase {
                            last_phase = phase.to_string();
                            emit(phase, msg);
                        }
                    }
                    tail.push(line);
                    if tail.len() > 20 {
                        tail.remove(0);
                    }
                }
                Ok(Ok(None)) => break,
                Ok(Err(_)) => break,
                Err(_) => continue, // 超时：回顶部检查取消位
            }
        }
    }

    let status = tokio::time::timeout(
        std::time::Duration::from_secs(AI_TIMEOUT_SECS),
        child.wait(),
    )
    .await
    .map_err(|_| {
        format!(
            "AI 任务超时（{} 分钟）。首次使用需下载模型（LaMa 约 198MB），\n\
             网络慢时可能很久。可先手动预热：把模型放到 {}",
            AI_TIMEOUT_SECS / 60,
            models_dir().to_string_lossy()
        )
    })?
    .map_err(|e| format!("等待任务结束失败: {}", e))?;

    if !status.success() {
        let detail = tail.join("\n");
        let sanitized = supertool_core::logic::log_sanitizer::sanitize_string(&detail);
        return Err(format!("AI 处理失败：{}", sanitized));
    }
    Ok(())
}

/// 换脸专用引导：基础环境在但缺 scikit-image / onnx 时，直接给补装命令。
pub fn face_install_hint() -> String {
    format!(
        "换脸功能需要额外的 Python 依赖（scikit-image、onnx）。\n\n\
         请执行：\n  \
         \"{}\" -m pip install scikit-image onnx\n",
        crate::commands::python_env::managed_venv_python().to_string_lossy()
    )
}

/// 未装解释器时的引导文案。
///
/// 直接复用 rembg 的引导（同一个托管 venv、同样的 PEP 668 问题）——
/// 区别只是要装的包不同，所以在其基础上补一句说明。
pub fn ai_install_hint() -> String {
    format!(
        "未找到可用的 AI 推理环境。\n\n\
         建议先在「智能抠图」里点「一键安装」装好运行环境\n\
         （会创建独立虚拟环境，不修改系统 Python）。\n\n\
         手动安装（可选）：\n  \
         <某解释器> -m venv \"{}\"\n  \
         \"{}\" -m pip install onnxruntime numpy pillow huggingface_hub scikit-image onnx\n",
        crate::commands::python_env::managed_venv_dir().to_string_lossy(),
        crate::commands::python_env::managed_venv_python().to_string_lossy()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_phase_extracts_known_phases() {
        assert_eq!(
            parse_phase("[downloading] 已下载 10%"),
            Some(("downloading", "已下载 10%"))
        );
        assert_eq!(parse_phase("[done] 修复完成"), Some(("done", "修复完成")));
        assert_eq!(parse_phase("[error] RuntimeError: x"), Some(("error", "RuntimeError: x")));
    }

    #[test]
    fn parse_phase_ignores_non_progress_lines() {
        // Python traceback 里也可能有方括号，不能盲目透传
        assert_eq!(parse_phase("Traceback (most recent call last):"), None);
        assert_eq!(parse_phase("  File \"x.py\", line 1"), None);
        assert_eq!(parse_phase("[unknown] 随便什么"), None);
        assert_eq!(parse_phase(""), None);
        // 方括号但没闭合
        assert_eq!(parse_phase("[downloading"), None);
    }

    #[test]
    fn script_is_embedded_and_non_empty() {
        // 内嵌脚本不能为空（路径写错会静默嵌入空串）
        assert!(AI_SCRIPT.len() > 5000, "内嵌脚本过短，可能是 include_str! 路径错了");
        assert!(AI_SCRIPT.contains("def main()"), "内嵌脚本缺少入口");
        assert!(AI_SCRIPT.contains("SUPERTOOL_AI_MODELS_DIR"), "脚本应支持模型目录覆盖");
    }

    #[test]
    fn models_dir_is_under_data_dir() {
        let d = models_dir();
        assert!(d.to_string_lossy().ends_with("ai-models"));
    }

    #[test]
    fn unknown_model_rejected_by_list() {
        // 白名单是防注入的第一道（模型名会被拼进命令行参数）
        assert!(AI_MODELS.contains(&"sam"));
        assert!(AI_MODELS.contains(&"lama"));
        assert!(AI_MODELS.contains(&"face"));
        assert!(!AI_MODELS.contains(&"../etc/passwd"));
    }

    #[test]
    fn script_supports_face_swap() {
        // 脚本必须真带 swap 子命令与 emap 处理（否则换脸命令会静默失败）
        assert!(AI_SCRIPT.contains("\"swap\""), "脚本缺少 swap 子命令");
        assert!(AI_SCRIPT.contains("buff2fs") || AI_SCRIPT.contains("emap"),
                "脚本未处理 emap（漏掉换脸结果不像源脸）");
        assert!(AI_SCRIPT.contains("inswapper_128.onnx"), "脚本缺少换脸模型引用");
        // face 是模型组：download 必须能展开成四个模型（含修复）
        assert!(AI_SCRIPT.contains("FACE_MODELS"), "脚本缺少换脸模型组定义");
    }

    #[test]
    fn script_supports_face_restore() {
        // 修复是**显式可选**（默认关）：GFPGAN 会把换脸结果修成蜡像，
        // 两轮实测都是负优化。脚本必须支持 --restore 开关而非默认执行。
        assert!(AI_SCRIPT.contains("gfpgan_1.4.onnx"), "脚本缺少修复模型引用");
        assert!(AI_SCRIPT.contains("_restore_face"), "脚本缺少修复函数");
        assert!(AI_SCRIPT.contains("--restore"), "脚本缺少 restore 开关");
        // gfpgan **不在** face 下载组里（不让用户默认白下 340MB）
        let group_pos = AI_SCRIPT.find("FACE_MODELS = [").expect("缺少 FACE_MODELS");
        let group_line = &AI_SCRIPT[group_pos..AI_SCRIPT.len().min(group_pos + 200)];
        assert!(!group_line.contains("gfpgan"), "gfpgan 不应默认进 face 组");
        // 迭代次数是可调常量（实测 2 次是甜点，3 次塑料化）
        assert!(AI_SCRIPT.contains("GFPGAN_ITERS"), "脚本缺少修复迭代常量");
    }

    #[test]
    fn restore_defaults_off() {
        // run_swap 的 restore 参数必须默认 false（否则等于没改）。
        // 签名跨多行且含中文（按字节切片会切在多字节字符中间 panic），
        // 所以不做窗口切片，直接全量搜签名形态。
        assert!(
            AI_SCRIPT.contains("output_path, restore=False"),
            "run_swap 的 restore 未默认关"
        );
        // Rust 侧 Option<bool> + unwrap_or(false)
        // （上面 ai_face_swap 已体现，这里锁脚本侧契约）
    }

    #[test]
    fn restore_guards_against_expression_rewrite() {
        // GFPGAN 对侧脸+大笑会把五官掰成正面闭嘴上扬 → 越修越糟。
        // 必须有守卫：检测嘴角漂移，超限就回退。
        assert!(AI_SCRIPT.contains("_restore_with_guard"), "脚本缺少修复守卫");
        assert!(AI_SCRIPT.contains("GFPGAN_MAX_MOUTH_DRIFT"), "脚本缺少嘴角漂移阈值");
        assert!(AI_SCRIPT.contains("_kps_geometry"), "脚本缺少尺度无关几何函数");
        // 守卫生效时的日志文案（也说明确实做了回退而不是静默失败）
        assert!(AI_SCRIPT.contains("已保留上一轮结果"), "守卫未实现回退分支");
    }

    #[test]
    fn restore_model_is_optional() {
        // 缺修复模型时应跳过修复而不是整体失败 —— 换脸已经完成，
        // 不该因为一个可选增强没下就让用户拿不到任何结果。
        assert!(AI_SCRIPT.contains("未下载修复模型，跳过细节修复"),
                "脚本未处理修复模型缺失的情况");
    }

    #[test]
    fn face_install_hint_mentions_extra_deps() {
        // 换脸额外依赖必须出现在引导文案里，否则用户不知道要补装什么
        let h = face_install_hint();
        assert!(h.contains("scikit-image"), "引导缺少 scikit-image");
        assert!(h.contains("onnx"), "引导缺少 onnx");
    }
}