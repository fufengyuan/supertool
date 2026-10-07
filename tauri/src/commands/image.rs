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

/// 移除图片背景（调用 python3 -m rembg）
#[tauri::command(rename_all = "camelCase")]
pub async fn image_remove_bg(path: String) -> Result<String, String> {
    ensure_output_dir()?;

    // 找一个装了 rembg 的 Python。
    //
    // 不再硬编码 `python3`：用户常把 rembg 装在 venv/conda 里（它依赖重），
    // 写死全局 python3 会导致"明明装了却报未安装"；Windows 上更是必失败
    // （那边叫 python 而非 python3）。探测逻辑见 `python_env` 模块。
    let python = crate::commands::python_env::find_python_with_module()
        .ok_or_else(crate::commands::python_env::install_hint)?;

    let output_path = output_path("remove_bg", "png")?;

    // 校验输入文件存在（以 - 开头的路径经 -- 分隔符避免被 argparse 当选项）
    if !std::path::Path::new(&path).is_file() {
        return Err("输入图片不存在或不可读".to_string());
    }

    // ⚠️ 用 `rembg` 可执行文件而非 `python -m rembg`（实测踩到）：
    // rembg 没有暴露 `__main__`，`python3 -m rembg` 直接报
    // "No module named rembg.__main__" —— 这条路径**从未成功过**。
    // 可执行文件与解释器同目录（venv 的 bin/ 或系统 bin/）。
    let rembg_bin = crate::commands::python_env::rembg_executable_for(&python)?;

    // 超时给足：**首次使用要下载模型（默认 bria-rmbg 约 1GB，慢网可能要十几分钟）**，
    // 原来只给 60 秒，必然超时 —— 那是"看起来像 bug 的必然失败"。
    // 这里给 20 分钟，并在超时提示里说清楚"可能正在下载模型"。
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(20 * 60),
        tokio::process::Command::new(&rembg_bin)
            .args(["i", "--", &path, &output_path])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| {
        "rembg 处理超时（20 分钟）。\n\
         首次使用需下载 AI 模型（默认约 1GB），网络慢时可能很久。\n\
         可先手动运行一次以完成下载：rembg i 任意图片.png 输出.png"
            .to_string()
    })?
    .map_err(|e| format!("执行rembg失败: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // 取更多行：rembg 的失败原因常在末尾（如 "No onnxruntime backend found"）
        let detail = stderr.lines().take(8).collect::<Vec<_>>().join("\n");
        // 错误信息尽量脱敏（密码/密钥/IP 等格式类敏感信息）；本地路径无法通用遮蔽，
        // 但错误仅回显本机用户、不上报远端，威胁可控
        let sanitized = supertool_core::logic::log_sanitizer::sanitize_string(&detail);
        return Err(format!("rembg处理失败: {}", sanitized));
    }

    Ok(output_path)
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

/// 一键安装 rembg。
///
/// 装到**探测优先级最高的那个 Python**（裸 `python3`/`python`，即用户 PATH 里的），
/// 因为那是最可能被后续探测命中的；装到其他解释器会导致"装完仍报未安装"。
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

    // 安装目标：优先用户显式指定的，其次 PATH 里的裸命令
    let target = std::env::var("SUPERTOOL_PYTHON")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            crate::commands::python_env::candidates_for_display()
                .into_iter()
                .find(|c| !c.contains('/')) // 裸命令 = 走 PATH 的那个
        })
        .unwrap_or_else(|| if cfg!(windows) { "python".into() } else { "python3".into() });

    // 安装耗时长（rembg 依赖 onnxruntime/opencv/numpy，约 700MB+），
    // 给足超时；kill_on_drop 防止用户取消后残留进程。
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(30 * 60),
        tokio::process::Command::new(&target)
            .args(["-m", "pip", "install", "rembg"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "安装超时（30 分钟）。请检查网络后重试。".to_string())?
    .map_err(|e| format!("无法启动 {}：{}。请确认已安装 Python 并加入 PATH。", target, e))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // 只回显尾部：pip 输出很长，全量返回会让前端日志爆掉
    let tail: String = {
        let combined = format!("{}\n{}", stdout, stderr);
        let lines: Vec<&str> = combined.lines().collect();
        let start = lines.len().saturating_sub(12);
        lines[start..].join("\n")
    };
    let sanitized = supertool_core::logic::log_sanitizer::sanitize_string(&tail);

    if !output.status.success() {
        return Err(format!(
            "安装失败（命令：{target} -m pip install rembg）：\n{sanitized}\n\n\
             常见原因：网络不通、pip 版本过旧、或该 Python 受系统保护（如 macOS 系统自带 \
             Python 不允许写入）。可改用虚拟环境后重试。"
        ));
    }

    // ⚠️ 必须清缓存：探测模块有负缓存，不清的话刚装好仍会报"未安装"
    crate::commands::python_env::invalidate_cache();

    // 装完立刻验证，避免"pip 说成功但其实装到了别处/装坏了"
    match crate::commands::python_env::find_python_with_module() {
        Some(p) => Ok(format!(
            "安装成功，已启用解释器：{}\n\n{}",
            p.to_string_lossy(),
            sanitized
        )),
        None => Err(format!(
            "pip 执行成功，但探测不到可用的 rembg。\n\
             可能装到了另一个 Python 解释器。请设置环境变量 SUPERTOOL_PYTHON \
             指向该解释器后重试。\n\n{}",
            sanitized
        )),
    }
}
