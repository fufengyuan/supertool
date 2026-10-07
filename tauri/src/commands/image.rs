use std::path::{Path, PathBuf};
use std::process::Command;
use image::{ImageReader, ImageDecoder};
use image::imageops::FilterType;
use uuid::Uuid;

fn output_dir() -> PathBuf {
    supertool_core::logic::data_dir::tmp_dir().join("image")
}

fn ensure_output_dir() -> Result<(), String> {
    let dir = output_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建输出目录失败: {}", e))
}

fn output_path(prefix: &str, ext: &str) -> Result<String, String> {
    let dir = output_dir();
    let uuid = Uuid::new_v4();
    Ok(dir.join(format!("{prefix}_{uuid}.{ext}")).to_string_lossy().to_string())
}

fn get_extension(path: &str) -> Result<String, String> {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .ok_or_else(|| format!("无法获取文件扩展名: {}", path))
}

fn save_image(img: &image::DynamicImage, output_path: &str) -> Result<(), String> {
    let ext = get_extension(output_path)?;
    match ext.as_str() {
        "jpg" | "jpeg" => {
            let mut file =
                std::fs::File::create(output_path).map_err(|e| format!("创建文件失败: {}", e))?;
            let rgb = img.to_rgb8();
            let (w, h) = rgb.dimensions();
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 90);
            encoder
                .encode(&rgb, w, h, image::ExtendedColorType::Rgb8)
                .map_err(|e| format!("JPEG编码失败: {}", e))?;
        }
        "png" => {
            img.save(output_path)
                .map_err(|e| format!("保存PNG失败: {}", e))?;
        }
        "webp" => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut file =
                std::fs::File::create(output_path).map_err(|e| format!("创建文件失败: {}", e))?;
            image::codecs::webp::WebPEncoder::new_lossless(&mut file)
                .encode(&rgba, w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| format!("WebP编码失败: {}", e))?;
        }
        "gif" => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut file =
                std::fs::File::create(output_path).map_err(|e| format!("创建文件失败: {}", e))?;
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut file);
            encoder
                .encode(&rgba, w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| format!("GIF编码失败: {}", e))?;
        }
        "bmp" => {
            img.save(output_path)
                .map_err(|e| format!("保存BMP失败: {}", e))?;
        }
        _ => return Err(format!("不支持的图片格式: {}", ext)),
    }
    Ok(())
}

/// 压缩图片为指定格式
#[tauri::command(rename_all = "camelCase")]
pub fn image_compress(path: String, quality: u8, format: String) -> Result<String, String> {
    ensure_output_dir()?;

    let mut img = ImageReader::open(&path)
        .map_err(|e| format!("打开图片失败: {}", e))?
        .decode()
        .map_err(|e| format!("解码图片失败: {}", e))?;
    // EXIF 方向修正：浏览器预览已自动旋转，裁剪/处理需对齐用户所见
    match ImageReader::open(&path)
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_decoder().map_err(|e| e.to_string()))
        .and_then(|mut d| d.orientation().map_err(|e| e.to_string()))
    {
        Ok(o) => { img.apply_orientation(o); }
        Err(_) => {}
    }

    let fmt = format.to_lowercase();
    let ext = match fmt.as_str() {
        "jpeg" | "jpg" => "jpg",
        "png" => "png",
        "webp" => "webp",
        _ => return Err(format!("不支持的压缩格式: {}", format)),
    };
    let output_path = output_path("compress", ext)?;

    let q = quality.min(100).max(1);
    match fmt.as_str() {
        "jpeg" | "jpg" => {
            let rgb = img.to_rgb8();
            let (w, h) = rgb.dimensions();
            let mut file =
                std::fs::File::create(&output_path).map_err(|e| format!("创建文件失败: {}", e))?;
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, q);
            encoder
                .encode(&rgb, w, h, image::ExtendedColorType::Rgb8)
                .map_err(|e| format!("JPEG编码失败: {}", e))?;
        }
        "png" => {
            // PNG 使用无损压缩，但可以通过 reduce_colors 降低位数来"压缩"
            img.save(&output_path)
                .map_err(|e| format!("保存PNG失败: {}", e))?;
        }
        "webp" => {
            // WebP: image crate 0.25 仅支持无损编码（有损需 image_webp crate）
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut file =
                std::fs::File::create(&output_path).map_err(|e| format!("创建文件失败: {}", e))?;
            image::codecs::webp::WebPEncoder::new_lossless(&mut file)
                .encode(&rgba, w, h, image::ExtendedColorType::Rgba8)
                .map_err(|e| format!("WebP编码失败: {}", e))?;
        }
        _ => unreachable!(),
    }

    Ok(output_path)
}

/// 调整图片尺寸
#[tauri::command(rename_all = "camelCase")]
pub fn image_resize(
    path: String,
    width: Option<u32>,
    height: Option<u32>,
    percent: Option<f32>,
    keep_aspect: bool,
) -> Result<String, String> {
    ensure_output_dir()?;

    let mut img = ImageReader::open(&path)
        .map_err(|e| format!("打开图片失败: {}", e))?
        .decode()
        .map_err(|e| format!("解码图片失败: {}", e))?;
    // EXIF 方向修正：浏览器预览已自动旋转，裁剪/处理需对齐用户所见
    match ImageReader::open(&path)
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_decoder().map_err(|e| e.to_string()))
        .and_then(|mut d| d.orientation().map_err(|e| e.to_string()))
    {
        Ok(o) => { img.apply_orientation(o); }
        Err(_) => {}
    }

    let (orig_w, orig_h) = (img.width(), img.height());

    let (new_w, new_h) = if let (Some(w), Some(h)) = (width, height) {
        // 用户明确指定了宽度和高度 → 优先使用
        if keep_aspect {
            let ratio = (w as f64 / orig_w as f64).min(h as f64 / orig_h as f64);
            (
                (orig_w as f64 * ratio).round() as u32,
                (orig_h as f64 * ratio).round() as u32,
            )
        } else {
            (w, h)
        }
    } else if let Some(w) = width {
        let ratio = w as f64 / orig_w as f64;
        (w, (orig_h as f64 * ratio).round() as u32)
    } else if let Some(h) = height {
        let ratio = h as f64 / orig_h as f64;
        ((orig_w as f64 * ratio).round() as u32, h)
    } else if let Some(pct) = percent {
        let ratio = pct / 100.0;
        (
            (orig_w as f64 * ratio as f64).round() as u32,
            (orig_h as f64 * ratio as f64).round() as u32,
        )
    } else {
        return Err("请提供宽度、高度或百分比参数".to_string());
    };

    if new_w == 0 || new_h == 0 {
        return Err("目标尺寸不能为0".to_string());
    }

    // 尺寸上限校验：防止超大目标导致内存分配失败（Rust alloc 失败直接 abort）。
    // 8192²×4B ≈ 256MiB RGBA 输出，Lanczos3 中间缓冲峰值可控，与 decode 侧 512MiB 限制对称
    const MAX_DIM: u32 = 8192;
    if new_w > MAX_DIM || new_h > MAX_DIM {
        return Err(format!("目标尺寸过大（单边最大 {}px），请使用更小的尺寸", MAX_DIM));
    }

    let resized = image::imageops::resize(&img, new_w, new_h, FilterType::Lanczos3);

    let ext = get_extension(&path)?;
    let output_path = output_path("resize", &ext)?;

    save_image(&image::DynamicImage::ImageRgba8(resized), &output_path)?;

    Ok(output_path)
}

/// 转换图片格式
#[tauri::command(rename_all = "camelCase")]
pub fn image_convert(path: String, target_format: String) -> Result<String, String> {
    ensure_output_dir()?;

    let mut img = ImageReader::open(&path)
        .map_err(|e| format!("打开图片失败: {}", e))?
        .decode()
        .map_err(|e| format!("解码图片失败: {}", e))?;
    // EXIF 方向修正：浏览器预览已自动旋转，裁剪/处理需对齐用户所见
    match ImageReader::open(&path)
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_decoder().map_err(|e| e.to_string()))
        .and_then(|mut d| d.orientation().map_err(|e| e.to_string()))
    {
        Ok(o) => { img.apply_orientation(o); }
        Err(_) => {}
    }

    let fmt = target_format.to_lowercase();
    let ext = match fmt.as_str() {
        "jpeg" | "jpg" => "jpg",
        "png" => "png",
        "webp" => "webp",
        "gif" => "gif",
        "bmp" => "bmp",
        _ => return Err(format!("不支持的目标格式: {}", target_format)),
    };

    let output_path = output_path("convert", ext)?;

    save_image(&img, &output_path)?;

    Ok(output_path)
}

/// 裁剪图片
#[tauri::command(rename_all = "camelCase")]
pub fn image_crop(
    path: String,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> Result<String, String> {
    ensure_output_dir()?;

    let mut img = ImageReader::open(&path)
        .map_err(|e| format!("打开图片失败: {}", e))?
        .decode()
        .map_err(|e| format!("解码图片失败: {}", e))?;
    // EXIF 方向修正：浏览器预览已自动旋转，裁剪/处理需对齐用户所见
    match ImageReader::open(&path)
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_decoder().map_err(|e| e.to_string()))
        .and_then(|mut d| d.orientation().map_err(|e| e.to_string()))
    {
        Ok(o) => { img.apply_orientation(o); }
        Err(_) => {}
    }

    let (img_w, img_h) = (img.width(), img.height());

    // 边界检查：裁剪区域不能超出图片范围
    if x >= img_w || y >= img_h {
        return Err(format!(
            "裁剪起点 ({}, {}) 超出图片范围 ({}x{})",
            x, y, img_w, img_h
        ));
    }

    // 自动截断超出范围的裁剪尺寸
    let actual_w = width.min(img_w - x);
    let actual_h = height.min(img_h - y);

    if actual_w == 0 || actual_h == 0 {
        return Err("裁剪区域无效：宽度或高度为0".to_string());
    }

    let cropped = image::imageops::crop_imm(&img, x, y, actual_w, actual_h).to_image();

    let ext = get_extension(&path)?;
    let output_path = output_path("crop", &ext)?;

    save_image(&image::DynamicImage::ImageRgba8(cropped), &output_path)?;

    Ok(output_path)
}

/// 抠图参数（全部可选，缺省用下面的默认值）。
///
/// 抽成结构体而不是一串参数：前端传的是 JSON，字段多且都可选，
/// 用结构体 + serde 默认值比手工逐个 `args.get()` 更清晰、也更好加字段。
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoveBgOptions {
    /// 模型名（rembg 的 `-m`）。
    ///
    /// 默认 `bria-rmbg`：质量最好，但**模型文件约 1GB**，首次下载可能十几分钟。
    /// 想要"立刻能用"可换 `u2netp`（约 5MB）/ `u2net`（约 176MB）。
    pub model: String,
    /// 开启 alpha matting（发丝/半透明边缘更精细，但明显更慢）。
    pub alpha_matting: bool,
    /// 只输出遮罩（灰度图），不输出抠好的图。
    pub only_mask: bool,
    /// 背景替换：`[r, g, b, a]`。与 `bg_image` 互斥（后者优先）。
    pub bg_color: Option<Vec<u8>>,
    /// 背景替换为图片（路径）。
    pub bg_image: Option<String>,
}

impl Default for RemoveBgOptions {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.to_string(),
            alpha_matting: false,
            only_mask: false,
            bg_color: None,
            bg_image: None,
        }
    }
}

/// 默认模型。
///
/// **保持 `bria-rmbg`**：实测质量确实最好（对复杂边缘/半透明物体效果明显优于
/// u2net 系）。代价是模型 1GB、首次下载慢 —— 这一点必须靠**界面上的明确提示
/// 与进度反馈**来消化，而不是偷偷降级成小模型。
const DEFAULT_MODEL: &str = "bria-rmbg";

/// 处理超时。
///
/// 20 分钟看着夸张，但**首次要下 1GB 模型**（实测 10 分 11 秒）。
/// 给太短会让"首次使用"变成必然失败；给太长又会让真的卡死时用户白等。
/// 折中：20 分钟，并在超时提示里引导用户先手动预热模型。
const REMOVE_BG_TIMEOUT_SECS: u64 = 20 * 60;

/// 把选项翻译成 rembg 的命令行参数。
///
/// 单独抽出来是为了**可测**：参数拼错（比如漏了 `-m`）会表现为"用了错的模型"
/// 或"参数被当成文件名"，很难从报错看出来。
fn build_rembg_args(opts: &RemoveBgOptions, input: &str, output: &str) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = vec!["i".into()];

    let model = opts.model.trim();
    if !model.is_empty() {
        // 只允许安全字符：模型名会被拼进命令行，虽然不经 shell，
        // 但带空格/换行的名字会让 rembg 报出难以理解的错误
        if !model.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(format!("模型名含非法字符: {}", model));
        }
        args.push("-m".into());
        args.push(model.to_string());
    }

    if opts.alpha_matting {
        args.push("-a".into());
    }
    if opts.only_mask {
        args.push("-om".into());
    }

    // 背景替换：图片优先于纯色（同时给了以图片为准，与 rembg 行为一致）
    if let Some(bg) = opts.bg_image.as_deref().filter(|s| !s.is_empty()) {
        args.push("-b".into());
        args.push(bg.to_string());
    } else if let Some(color) = opts.bg_color.as_ref() {
        if color.len() != 4 {
            return Err(format!(
                "背景色需要 4 个分量 [r,g,b,a]，实际收到 {} 个",
                color.len()
            ));
        }
        args.push("-bgc".into());
        for c in color {
            args.push(c.to_string());
        }
    }

    // `--` 之后一律按位置参数解析：防止以 `-` 开头的路径被 argparse 当选项
    args.push("--".into());
    args.push(input.to_string());
    args.push(output.to_string());
    Ok(args)
}

/// 解析 rembg 的 stderr，尽力识别当前阶段（用于给用户进度反馈）。
///
/// rembg 没有结构化的进度输出，只能从文本里推断。识别不出就返回"处理中" ——
/// **不要为了好看而编造进度百分比**，那会让用户误以为有精确进展。
fn detect_phase(line: &str) -> Option<&'static str> {
    let l = line.to_lowercase();
    if l.contains("downloading") || l.contains("download") {
        Some("downloading-model")
    } else if l.contains("loading") {
        Some("loading-model")
    } else if l.contains("error") || l.contains("traceback") {
        Some("error")
    } else {
        None
    }
}

use tauri::Emitter as _;

/// 移除图片背景（智能抠图）。
///
/// # 为什么改进度反馈
///
/// 首次使用要下 **1GB 模型**（实测 10 分钟），原来界面只有一个转圈 ——
/// 用户完全无法区分"正在下载"和"卡死了"，很容易中途强杀。
/// 现在通过 `remove-bg-progress` 事件把阶段推给前端（可显示"正在下载模型"）。
///
/// # 为什么支持取消
///
/// 同样因为耗时长：用户点了之后想换参数/换图，却只能干等。
/// 用 `remove-bg-cancel` 命令置取消位，主循环检测后 `kill_on_drop` 终止子进程。
#[tauri::command(rename_all = "camelCase")]
pub async fn image_remove_bg(
    app: tauri::AppHandle,
    path: String,
    options: Option<RemoveBgOptions>,
) -> Result<String, String> {
    ensure_output_dir()?;
    let opts = options.unwrap_or_default();

    // 校验输入文件存在（以 - 开头的路径经 -- 分隔符避免被 argparse 当选项）
    if !std::path::Path::new(&path).is_file() {
        return Err("输入图片不存在或不可读".to_string());
    }

    // 备份图也要存在，否则 rembg 会在最后一步才失败（浪费前面的处理时间）
    if let Some(bg) = opts.bg_image.as_deref().filter(|s| !s.is_empty()) {
        if !std::path::Path::new(bg).is_file() {
            return Err(format!("背景图片不存在: {}", bg));
        }
    }

    let python = crate::commands::python_env::find_python_with_module()
        .ok_or_else(crate::commands::python_env::install_hint)?;
    let rembg_bin = crate::commands::python_env::rembg_executable_for(&python)?;

    // 只输出遮罩时用 png（灰度），否则也用 png（保留 alpha 通道）
    let output_path = output_path("remove_bg", "png")?;
    let args = build_rembg_args(&opts, &path, &output_path)?;

    // 注册取消令牌（前端调 remove_bg_cancel 置位）
    let cancel = crate::commands::remove_bg_state::register();
    let _guard = crate::commands::remove_bg_state::Guard; // Drop 时自动注销

    let emit = |phase: &str, message: &str| {
        let _ = app.emit(
            "remove-bg-progress",
            serde_json::json!({ "phase": phase, "message": message }),
        );
    };

    emit("starting", "正在启动 rembg…");

    let mut child = tokio::process::Command::new(&rembg_bin)
        .args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("无法启动 rembg（{}）：{}", rembg_bin.to_string_lossy(), e))?;

    // 读 stderr 推断阶段并推送进度；同时支持取消。
    //
    // 不用 `child.wait_with_output()`：那会等到进程结束才拿到输出，
    // 期间无法推送任何进度 —— 正是我们要修的问题。
    let stderr = child.stderr.take();
    let mut stderr_tail: Vec<String> = Vec::new();
    if let Some(stderr) = stderr {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut lines = BufReader::new(stderr).lines();
        let mut last_phase = String::new();
        loop {
            if cancel.is_cancelled() {
                let _ = child.kill().await;
                return Err("已取消".to_string());
            }
            // 带超时的单行读取：既保证能周期检查取消位，又不会漏掉进度
            match tokio::time::timeout(std::time::Duration::from_millis(300), lines.next_line()).await
            {
                Ok(Ok(Some(line))) => {
                    if let Some(phase) = detect_phase(&line) {
                        if phase != last_phase {
                            last_phase = phase.to_string();
                            emit(phase, line.trim());
                        }
                    }
                    // 只留尾部若干行用于失败时展示
                    stderr_tail.push(line);
                    if stderr_tail.len() > 20 {
                        stderr_tail.remove(0);
                    }
                }
                Ok(Ok(None)) => break, // EOF：进程结束
                Ok(Err(_)) => break,
                Err(_) => continue, // 超时：回到循环顶部检查取消位
            }
        }
    }

    // stderr 读完后等进程收尾（模型加载/推理阶段不会有输出，这里会阻塞到结束）
    let status = tokio::time::timeout(
        std::time::Duration::from_secs(REMOVE_BG_TIMEOUT_SECS),
        child.wait(),
    )
    .await
    .map_err(|_| {
        format!(
            "抠图超时（{} 分钟）。\n\
             首次使用需下载 AI 模型（{} 约 1GB），网络慢时可能很久。\n\
             建议先手动预热：rembg i 任意图片.png 输出.png",
            REMOVE_BG_TIMEOUT_SECS / 60,
            if opts.model.is_empty() { DEFAULT_MODEL } else { &opts.model }
        )
    })?
    .map_err(|e| format!("等待 rembg 结束失败: {}", e))?;

    if !status.success() {
        let detail = stderr_tail
            .iter()
            .rev()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        let sanitized = supertool_core::logic::log_sanitizer::sanitize_string(&detail);
        // 常见失败给一句人话解释，避免用户对着 Python traceback 发懵
        let extra = if sanitized.contains("onnxruntime") || sanitized.contains("No onnxruntime") {
            "\n\n提示：缺少推理后端。请执行 \"rembg[cpu,cli]\" 的完整安装。"
        } else if sanitized.contains("No such file") || sanitized.contains("not found") {
            "\n\n提示：模型文件可能未下载完整，请检查网络后重试。"
        } else {
            ""
        };
        return Err(format!("抠图失败：{}{}", sanitized, extra));
    }

    // 结果文件校验：进程返回 0 但没产出文件是可能的（如 -om 参数与输出扩展名不匹配）
    if !std::path::Path::new(&output_path).is_file() {
        return Err("rembg 执行成功但未生成输出文件，请尝试更换模型".to_string());
    }

    emit("done", "完成");
    Ok(output_path)
}

/// 取消正在进行的抠图。
///
/// 前端在用户点"取消"时调用。取消是**尽力而为**的：若任务刚好已完成，
/// 本次调用无副作用（返回 false 表示"没有正在进行的任务"）。
#[tauri::command(rename_all = "camelCase")]
pub fn remove_bg_cancel() -> bool {
    crate::commands::remove_bg_state::cancel_current()
}

/// 清理图片处理产物目录（tmp/image/）中超过 max_age_hours 的旧文件，返回删除数量。
/// 只清理本模块产物，不触碰 tmp 顶层其他模块（lan/cicd 等）的临时文件。
#[tauri::command(rename_all = "camelCase")]
pub fn clean_temp_dir(max_age_hours: u64) -> Result<u64, String> {
    let image_dir = output_dir();
    if !image_dir.exists() {
        return Ok(0);
    }
    let now = std::time::SystemTime::now();
    let mut deleted = 0u64;
    for entry in std::fs::read_dir(&image_dir).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Ok(metadata) = path.metadata() {
                if let Ok(modified) = metadata.modified() {
                    if let Ok(duration) = now.duration_since(modified) {
                        if duration.as_secs() > max_age_hours.saturating_mul(3600) {
                            let _ = std::fs::remove_file(&path);
                            deleted += 1;
                        }
                    }
                }
            }
        }
    }
    Ok(deleted)
}

// ==================== rembg 环境状态与安装 ====================
//
// 交互改进：原来用户只能在"处理失败"的报错里看到"未安装 rembg"，
// 且不知道该往哪个 Python 装。现在提供状态查询（界面可提前提示）
// 与一键安装（省去用户手敲命令、也避免装错解释器）。

/// rembg 环境状态（供前端展示安装引导）。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RembgStatus {
    /// 是否有可用的 Python 且装了 rembg。
    pub available: bool,
    /// 探测到的 Python 路径（不可用时为 None）。
    pub python: Option<String>,
    /// 未安装时的引导文案（含正确的安装命令）。
    pub hint: Option<String>,
    /// 候选解释器列表（便于用户理解为什么"装了却没找到"）。
    pub candidates: Vec<String>,
}

/// 查询 rembg 环境状态。
#[tauri::command(rename_all = "camelCase")]
pub fn rembg_status() -> RembgStatus {
    let python = crate::commands::python_env::find_python_with_module();
    let available = python.is_some();
    RembgStatus {
        available,
        python: python.map(|p| p.to_string_lossy().to_string()),
        hint: if !available {
            Some(crate::commands::python_env::install_hint())
        } else {
            None
        },
        candidates: crate::commands::python_env::candidates_for_display(),
    }
}

/// 安装互斥锁：防止用户连点导致**并行跑多个 pip install**。
///
/// 并行安装同一包会互相踩 site-packages（轻则报错，重则装出损坏的半成品环境），
/// 且会成倍占用带宽。这里用 TryLock 语义：正在装就直接告知"正在进行中"。
static INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 识别 pip 的 PEP 668 拒绝，给出**可操作**的解释。
///
/// 这个错误信息本身很长且夹带官方文档链接，直接甩给用户会让人不知所措。
/// 这里翻译成"为什么失败 + 我们怎么绕开"。
fn explain_pip_failure(raw: &str) -> String {
    if raw.contains("externally-managed-environment") || raw.contains("EXTERNALLY-MANAGED") {
        "该 Python 受系统保护（PEP 668），pip 拒绝直接安装。\n\
         这通常出现在 Homebrew 或系统自带的 Python 上 —— 强行加 \
         --break-system-packages 可能弄坏它们，因此本程序不使用该开关。\n\
         正常情况下一键安装会自动改用独立虚拟环境，不应走到这里；\n\
         若你手动执行过安装命令，请改用虚拟环境后重试。"
            .to_string()
    } else if raw.contains("No matching distribution found") {
        "找不到适配该 Python 版本的安装包。\n\
         常见原因是 Python 版本过新（如 3.14）—— onnxruntime 等依赖的轮子\
         尚未发布。请改用 Python 3.10~3.13 重试。"
            .to_string()
    } else if raw.contains("No module named venv") || raw.contains("ensurepip") {
        "该系统缺少 venv 组件。Debian/Ubuntu 可执行：sudo apt install python3-venv"
            .to_string()
    } else if raw.contains("Could not find a version")
        || raw.contains("ConnectionError")
        || raw.contains("timed out")
        || raw.contains("Temporary failure")
    {
        "无法连接软件源。请检查网络或代理设置后重试。".to_string()
    } else {
        String::new()
    }
}

/// 一键安装 rembg（**装进托管虚拟环境**）。
///
/// # 为什么是虚拟环境而不是直接 pip install
///
/// 实测：GUI 应用从 Finder 启动时 PATH 解析到的 `python3` 是 **Homebrew 的
/// Python**，它带 PEP 668 的 `EXTERNALLY-MANAGED` 标记 —— 直接
/// `pip install rembg` 必然失败：
///
/// ```text
/// error: externally-managed-environment
/// ... you can override ... by passing --break-system-packages
/// ... Failure to do this can result in a broken Homebrew installation.
/// ```
///
/// 那个开关官方明确警告可能弄坏 Homebrew，不能用。正解是虚拟环境：
/// 不触碰用户环境，rembg 的 650MB 依赖也更好管理。
///
/// 于是流程改为：
/// 1. 找一个 **Python ≥ 3.10** 的解释器作 base
///    （3.14 太新，onnxruntime 还没有对应轮子 —— 实测会失败）
/// 2. 在**数据目录**下建 venv（随数据一起迁移/备份）
/// 3. 往 venv 里装 `rembg[cpu,cli]`（两个 extra 都必需：
///    缺 cpu → 没有 onnxruntime 后端；缺 cli → 没有 rembg 可执行文件）
///
/// 返回安装日志尾部（成功/失败都有），失败时给出可读原因。
#[tauri::command(rename_all = "camelCase")]
pub async fn rembg_install() -> Result<String, String> {
    // 互斥：已在安装中则直接返回，避免并行 pip 互相踩踏
    if INSTALLING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Err("正在安装中，请等待当前安装完成。".to_string());
    }
    // 用 guard 保证**任何返回路径**（含 ? 提前返回、panic）都会释放锁，
    // 否则一次失败就会让安装功能永久不可用。
    struct InstallGuard;
    impl Drop for InstallGuard {
        fn drop(&mut self) {
            INSTALLING.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let _guard = InstallGuard;

    use crate::commands::python_env as py;

    // ── 1. 找 base 解释器（版本必须够新，又不能太新）──
    let (base, base_ver) = py::find_usable_base_python().ok_or_else(|| {
        format!(
            "未找到 Python {}.{} 及以上的解释器，无法创建安装环境。\n\n             请先安装 Python：\n             · macOS：brew install python@3.13\n             · Debian/Ubuntu：sudo apt install python3 python3-venv\n             · Windows：从 python.org 安装 3.11~3.13",
            py::MIN_BASE_VERSION.0,
            py::MIN_BASE_VERSION.1
        )
    })?;

    // ── 2. 准备托管 venv（已存在则复用）──
    let venv_python = py::ensure_managed_venv(&base)?;

    // ── 3. 往 venv 里装 ──
    // 先升级 pip：老 pip 解析 extra 与轮子标签时容易出错
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        tokio::process::Command::new(&venv_python)
            .args(["-m", "pip", "install", "--upgrade", "pip"])
            .kill_on_drop(true)
            .output(),
    )
    .await;

    // 安装耗时长（onnxruntime/opencv/numpy，实测约 650MB），给足超时；
    // kill_on_drop 防止用户取消后残留进程。
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(30 * 60),
        tokio::process::Command::new(&venv_python)
            .args(["-m", "pip", "install", "rembg[cpu,cli]"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "安装超时（30 分钟）。请检查网络后重试。".to_string())?
    .map_err(|e| format!("无法启动虚拟环境中的 Python：{}", e))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // 只回显尾部：pip 输出很长，全量返回会让前端日志爆掉
    let combined = format!("{}
{}", stdout, stderr);
    let tail: String = {
        let lines: Vec<&str> = combined.lines().collect();
        let start = lines.len().saturating_sub(12);
        lines[start..].join("
")
    };
    let sanitized = supertool_core::logic::log_sanitizer::sanitize_string(&tail);

    if !output.status.success() {
        let why = explain_pip_failure(&combined);
        return Err(format!(
            "安装失败（Python {base_ver}，虚拟环境 {venv_dir}）：\n{sanitized}\n\n{why}",
            base_ver = base_ver,
            venv_dir = py::managed_venv_dir().to_string_lossy(),
        ));
    }

    // ⚠️ 必须清缓存：探测模块有负缓存，不清的话刚装好仍会报"未安装"
    py::invalidate_cache();

    // 装完立刻验证，避免"pip 说成功但其实装坏了"。
    // 注意：验证必须确认 onnxruntime 后端存在（见 PROBE_SCRIPT），
    // 只看"pip 成功"不够 —— 缺 extra 时 pip 一样会成功。
    match py::find_python_with_module() {
        Some(p) => Ok(format!(
            "安装成功。\n已启用解释器：{}\n安装位置：{}\n\n{}",
            p.to_string_lossy(),
            py::managed_venv_dir().to_string_lossy(),
            sanitized
        )),
        None => Err(format!(
            "pip 报告成功，但验证时仍不可用（缺少 onnxruntime 后端或 rembg 命令）。\n\
             请尝试删除目录后重装：{}\n\n{}",
            py::managed_venv_dir().to_string_lossy(),
            sanitized
        )),
    }
}

#[cfg(test)]
mod remove_bg_args_tests {
    use super::*;

    fn opts() -> RemoveBgOptions {
        RemoveBgOptions::default()
    }

    #[test]
    fn default_args_use_default_model_and_positional_separator() {
        let a = build_rembg_args(&opts(), "in.png", "out.png").unwrap();
        assert_eq!(a[0], "i", "首参必须是子命令 i");
        assert!(a.windows(2).any(|w| w == ["-m", DEFAULT_MODEL]), "应带默认模型: {:?}", a);
        // `--` 必须存在且在所有位置参数之前：否则 - 开头的路径会被当选项
        let sep = a.iter().position(|x| x == "--").expect("必须有 -- 分隔符");
        assert_eq!(a[sep + 1], "in.png");
        assert_eq!(a[sep + 2], "out.png");
    }

    #[test]
    fn alpha_matting_and_only_mask_flags() {
        let mut o = opts();
        o.alpha_matting = true;
        o.only_mask = true;
        let a = build_rembg_args(&o, "i.png", "o.png").unwrap();
        assert!(a.contains(&"-a".to_string()), "alpha matting 标志缺失");
        assert!(a.contains(&"-om".to_string()), "only mask 标志缺失");
    }

    #[test]
    fn bg_image_takes_priority_over_color() {
        let mut o = opts();
        o.bg_color = Some(vec![255, 0, 0, 255]);
        o.bg_image = Some("/tmp/bg.png".into());
        let a = build_rembg_args(&o, "i.png", "o.png").unwrap();
        assert!(a.contains(&"-b".to_string()), "应使用背景图片");
        assert!(!a.contains(&"-bgc".to_string()), "同时给两者时图片优先，不应再传纯色");
    }

    #[test]
    fn bg_color_expands_to_four_components() {
        let mut o = opts();
        o.bg_color = Some(vec![10, 20, 30, 255]);
        let a = build_rembg_args(&o, "i.png", "o.png").unwrap();
        let i = a.iter().position(|x| x == "-bgc").expect("应有 -bgc");
        assert_eq!(&a[i + 1..i + 5], ["10", "20", "30", "255"]);
    }

    #[test]
    fn rejects_malformed_bg_color() {
        let mut o = opts();
        o.bg_color = Some(vec![1, 2, 3]); // 少一个分量
        let err = build_rembg_args(&o, "i.png", "o.png").unwrap_err();
        assert!(err.contains("4 个分量"), "应明确说明需要 4 个分量: {}", err);
    }

    #[test]
    fn rejects_model_name_with_illegal_chars() {
        let mut o = opts();
        o.model = "evil; rm -rf /".into();
        let err = build_rembg_args(&o, "i.png", "o.png").unwrap_err();
        assert!(err.contains("非法字符"), "应拒绝含非法字符的模型名: {}", err);
    }

    #[test]
    fn accepts_real_model_names() {
        // 覆盖 rembg 实际提供的几类命名风格，确保校验规则不过严
        for m in ["bria-rmbg", "u2net", "u2netp", "isnet-general-use", "silueta", "u2net_human_seg"] {
            let mut o = opts();
            o.model = m.into();
            assert!(build_rembg_args(&o, "i.png", "o.png").is_ok(), "{} 应被接受", m);
        }
    }

    #[test]
    fn empty_model_omits_flag() {
        // 空模型名应"不传 -m"（让 rembg 用它自己的默认），而不是传一个空的
        let mut o = opts();
        o.model = String::new();
        let a = build_rembg_args(&o, "i.png", "o.png").unwrap();
        assert!(!a.contains(&"-m".to_string()), "空模型名不应传 -m");
    }

    #[test]
    fn detect_phase_recognizes_known_messages() {
        assert_eq!(detect_phase("Downloading data from ..."), Some("downloading-model"));
        assert_eq!(detect_phase("loading model"), Some("loading-model"));
        assert_eq!(detect_phase("Traceback (most recent call last):"), Some("error"));
        // 不认识的行返回 None（不编造进度）
        assert_eq!(detect_phase("some random output"), None);
    }

    #[test]
    fn dash_prefixed_paths_are_safe_after_separator() {
        // - 开头的路径必须落在 -- 之后，否则会被 argparse 当选项
        let a = build_rembg_args(&opts(), "-weird-name.png", "o.png").unwrap();
        let sep = a.iter().position(|x| x == "--").unwrap();
        let in_pos = a.iter().position(|x| x == "-weird-name.png").unwrap();
        assert!(in_pos > sep, "- 开头的路径必须在 -- 之后");
    }
}
