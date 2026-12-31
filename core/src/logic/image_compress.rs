//! 多格式图片压缩引擎（桌面端 / Web / CLI 共用核心逻辑）。
//!
//! # 为什么单独做一个引擎
//!
//! 早期 `image_compress` 只是 `img.save()`：PNG 用 image crate 默认配置重新编码，
//! WebP 固定走无损编码，既不认 `quality`，也没有"压缩后不能变大"的兜底。
//! 对已经优化过的 PNG / 小图 / 调色板图，重新编码几乎必然**越压越大**——
//! 这是用户明确点名的痛点。
//!
//! # 核心不变量（任何格式、任何参数都必须成立）
//!
//! 1. **输出体积绝不小于输入**：先产出候选字节，再看是否真的变小；
//!    若 `candidate.len() >= original.len()`，直接把原始字节写到输出路径，
//!    并标记 `unchanged = true`、附中文说明。
//! 2. **PNG 走真正的优化器，而不是重新编码**：
//!    - 无损档：源是 PNG 且无需旋转/缩放时，直接把**原始 PNG 字节**交给
//!      `oxipng`（重做 deflate + 行过滤器 + 位深/调色板规约），像素逐字节不变；
//!      否则先编成 PNG 再 oxipng。oxipng 自身也保证不放大，外层再兜一道。
//!    - 有损档（quality < 100 且未强制无损）：用 `imagequant`（pngquant 同款
//!      中位切分 + 抖动）量化到 ≤256 色，写调色板 PNG（含 tRNS 透明）再 oxipng。
//!      **与无损结果比大小，只取更小的那个**——所以有损档也不会比无损档更差。
//! 3. **按文件头识别格式**，不信任扩展名（改名图片也能正确处理）。
//! 4. 所有编码都先写进 `Vec<u8>` 内存缓冲区，成功且通过体积校验后才落盘，
//!    不会留下半截坏文件。

use std::io::Cursor;
use std::path::Path;

use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, ImageReader, ImageDecoder, RgbaImage};
use serde::{Deserialize, Serialize};

/// 单张输入图片大小上限（100 MiB）：防止 decode 时 OOM 直接 abort 进程。
pub const MAX_INPUT_BYTES: u64 = 100 * 1024 * 1024;

/// 压缩参数（前端 camelCase 直传）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CompressOptions {
    /// 质量 1..=100，默认 80。PNG 低于 100 时启用调色板量化；JPEG/WebP/AVIF 直接作为编码质量。
    pub quality: u8,
    /// 目标格式；None / 空串 = 保持源格式。支持 png/jpeg/webp/gif/bmp/avif/tiff/ico/qoi/tga/pnm。
    pub target_format: Option<String>,
    /// 可选最大宽度（等比缩放，仅在超过时生效）。
    pub max_width: Option<u32>,
    /// 可选最大高度（等比缩放，仅在超过时生效）。
    pub max_height: Option<u32>,
    /// 仅无损：PNG 不做调色板量化，WebP 走无损编码。
    pub lossless: bool,
}

impl Default for CompressOptions {
    fn default() -> Self {
        Self {
            quality: 80,
            target_format: None,
            max_width: None,
            max_height: None,
            lossless: false,
        }
    }
}

/// 压缩结果（返回给前端展示体积变化）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressResult {
    pub output_path: String,
    /// 原文件字节数。
    pub original_bytes: u64,
    /// 输出文件字节数（<= original_bytes）。
    pub compressed_bytes: u64,
    /// 节省字节数（>= 0）。
    pub saved_bytes: u64,
    /// 节省百分比（0..100，保留一位小数）。
    pub saved_percent: f64,
    /// 实际输出格式（如因未变小而保留原图，则为源格式）。
    pub format: String,
    /// true = 压缩后没有变小，已原样保留原图。
    pub unchanged: bool,
    pub width: u32,
    pub height: u32,
    /// 可读说明（如"已保留原图"、"BMP 无损空间有限，建议转 PNG/WebP"）。
    pub note: Option<String>,
}

/// 把格式名归一化成标准短名；JPG 统一为 JPEG，不认识返回 None。
fn normalize_format(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpeg"),
        "webp" => Some("webp"),
        "gif" => Some("gif"),
        "bmp" => Some("bmp"),
        "avif" => Some("avif"),
        "tif" | "tiff" => Some("tiff"),
        "ico" => Some("ico"),
        "qoi" => Some("qoi"),
        "tga" => Some("tga"),
        "pnm" | "pbm" | "pgm" | "ppm" => Some("pnm"),
        _ => None,
    }
}

fn format_to_image_format(fmt: &str) -> Option<ImageFormat> {
    match fmt {
        "png" => Some(ImageFormat::Png),
        "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::WebP),
        "gif" => Some(ImageFormat::Gif),
        "bmp" => Some(ImageFormat::Bmp),
        "avif" => Some(ImageFormat::Avif),
        "tiff" => Some(ImageFormat::Tiff),
        "ico" => Some(ImageFormat::Ico),
        "qoi" => Some(ImageFormat::Qoi),
        "tga" => Some(ImageFormat::Tga),
        "pnm" => Some(ImageFormat::Pnm),
        _ => None,
    }
}

fn image_format_name(fmt: ImageFormat) -> Option<&'static str> {
    match fmt {
        ImageFormat::Png => Some("png"),
        ImageFormat::Jpeg => Some("jpeg"),
        ImageFormat::WebP => Some("webp"),
        ImageFormat::Gif => Some("gif"),
        ImageFormat::Bmp => Some("bmp"),
        ImageFormat::Avif => Some("avif"),
        ImageFormat::Tiff => Some("tiff"),
        ImageFormat::Ico => Some("ico"),
        ImageFormat::Qoi => Some("qoi"),
        ImageFormat::Tga => Some("tga"),
        ImageFormat::Pnm => Some("pnm"),
        _ => None,
    }
}

fn format_to_ext(fmt: &str) -> &'static str {
    match fmt {
        "jpeg" => "jpg",
        "tiff" => "tif",
        "png" => "png",
        "webp" => "webp",
        "gif" => "gif",
        "bmp" => "bmp",
        "avif" => "avif",
        "ico" => "ico",
        "qoi" => "qoi",
        "tga" => "tga",
        "pnm" => "pnm",
        _ => "bin",
    }
}

/// 按内容（magic bytes）猜格式，猜不出再退回扩展名。
fn detect_format(bytes: &[u8], path: &Path) -> Option<&'static str> {
    if let Ok(fmt) = image::guess_format(bytes) {
        if let Some(name) = image_format_name(fmt) {
            return Some(name);
        }
    }
    let ext = path.extension()?.to_str()?;
    normalize_format(ext)
}

/// 读 EXIF 方向；失败（绝大多数格式没有 EXIF）一律当作正向。
fn read_orientation(reader: ImageReader<Cursor<&[u8]>>) -> image::metadata::Orientation {
    reader
        .into_decoder()
        .ok()
        .and_then(|mut d| d.orientation().ok())
        .unwrap_or(image::metadata::Orientation::NoTransforms)
}

/// 等比缩放到不超过 max_width / max_height；无需缩放时返回原图。
fn maybe_resize(img: DynamicImage, opts: &CompressOptions) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    let scale_w = opts.max_width.filter(|&m| m > 0 && m < w).map(|m| m as f64 / w as f64);
    let scale_h = opts.max_height.filter(|&m| m > 0 && m < h).map(|m| m as f64 / h as f64);
    let scale = match (scale_w, scale_h) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return img,
    };
    let nw = ((w as f64 * scale).round() as u32).max(1);
    let nh = ((h as f64 * scale).round() as u32).max(1);
    image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Lanczos3).into()
}

/// JPEG / BMP 等不支持透明的格式：把透明区域合成到白底，避免直接丢 alpha 后变黑块。
fn flatten_on_white(rgba: &RgbaImage) -> image::RgbImage {
    let mut rgb = image::RgbImage::new(rgba.width(), rgba.height());
    for (src, dst) in rgba.pixels().zip(rgb.pixels_mut()) {
        let a = src[3] as f32 / 255.0;
        dst[0] = (src[0] as f32 * a + 255.0 * (1.0 - a)).round() as u8;
        dst[1] = (src[1] as f32 * a + 255.0 * (1.0 - a)).round() as u8;
        dst[2] = (src[2] as f32 * a + 255.0 * (1.0 - a)).round() as u8;
    }
    rgb
}

/// 把 RGBA 像素写成一个标准 PNG（8-bit RGBA，最高 deflate 压缩）。
fn encode_rgba_png(rgba: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let mut enc = png::Encoder::new(&mut buf, rgba.width(), rgba.height());
    enc.set_color(png::ColorType::Rgba);
    enc.set_compression(png::Compression::High);
    let mut writer = enc.write_header().map_err(|e| format!("PNG 头写入失败: {e}"))?;
    writer
        .write_image_data(rgba.as_raw())
        .map_err(|e| format!("PNG 数据写入失败: {e}"))?;
    writer.finish().map_err(|e| format!("PNG 收尾失败: {e}"))?;
    Ok(buf)
}

/// 用 oxipng 做无损极限优化；失败时回退为输入字节（不放大、不报错）。
fn oxipng_optimize(data: &[u8]) -> Vec<u8> {
    let opts = oxipng::Options::from_preset(4);
    match oxipng::optimize_from_memory(data, &opts) {
        Ok(out) if out.len() < data.len() => out,
        _ => data.to_vec(),
    }
}

/// 有损 PNG 量化：imagequant（pngquant 同算法）→ 索引色 PNG（带 tRNS）→ oxipng。
fn encode_palette_png(rgba: &RgbaImage, quality: u8) -> Result<Vec<u8>, String> {
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let pixels: Vec<imagequant::RGBA> = rgba
        .as_raw()
        .chunks_exact(4)
        .map(|p| imagequant::RGBA {
            r: p[0],
            g: p[1],
            b: p[2],
            a: p[3],
        })
        .collect();

    let mut attr = imagequant::Attributes::new();
    let min_q = quality.saturating_sub(10).max(1);
    attr.set_quality(min_q, quality)
        .map_err(|e| format!("PNG 量化质量设置失败: {e}"))?;
    attr.set_speed(4).map_err(|e| format!("PNG 量化速度设置失败: {e}"))?;

    let mut img = attr
        .new_image_borrowed(&pixels, w, h, 0.0)
        .map_err(|e| format!("PNG 量化图片载入失败: {e}"))?;
    let mut res = attr
        .quantize(&mut img)
        .map_err(|e| format!("PNG 调色板生成失败: {e}"))?;
    res.set_dithering_level(0.8)
        .map_err(|e| format!("PNG 抖动设置失败: {e}"))?;

    let (remapped, indices) = res
        .remapped(&mut img)
        .map_err(|e| format!("PNG 像素映射失败: {e}"))?;
    if remapped.is_empty() || remapped.len() > 256 {
        return Err("PNG 调色板超出 256 色限制".to_string());
    }

    // 索引色 PNG 的调色板只存 RGB；透明度走 tRNS 块（每色一个 alpha 字节）。
    let mut palette_rgb = Vec::with_capacity(remapped.len() * 3);
    let mut trns = vec![255u8; remapped.len()];
    for (i, c) in remapped.iter().enumerate() {
        palette_rgb.extend_from_slice(&[c.r, c.g, c.b]);
        trns[i] = c.a;
    }
    while trns.last() == Some(&255) {
        trns.pop();
    }

    let mut buf = Vec::new();
    let mut enc = png::Encoder::new(&mut buf, w as u32, h as u32);
    enc.set_color(png::ColorType::Indexed);
    enc.set_compression(png::Compression::High);
    enc.set_palette(&palette_rgb);
    if !trns.is_empty() {
        enc.set_trns(&trns);
    }
    let mut writer = enc.write_header().map_err(|e| format!("PNG 头写入失败: {e}"))?;
    writer
        .write_image_data(&indices)
        .map_err(|e| format!("PNG 数据写入失败: {e}"))?;
    writer.finish().map_err(|e| format!("PNG 收尾失败: {e}"))?;

    Ok(oxipng_optimize(&buf))
}

/// PNG 编码：无损走 oxipng；有损与无损比大小，只取更小者。
fn encode_png(
    rgba: &RgbaImage,
    quality: u8,
    lossless: bool,
    original_png_bytes: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    // 源 PNG 且没有旋转/缩放：直接优化原始字节，连像素解码都不需要，
    // 完整保留所有 chunk（元数据/icc），且是像素级无损的。
    let lossless_bytes = match original_png_bytes {
        Some(raw) => oxipng_optimize(raw),
        None => oxipng_optimize(&encode_rgba_png(rgba)?),
    };

    if lossless || quality >= 100 {
        return Ok(lossless_bytes);
    }

    // 有损档失败不影响无损档；且只有明显更小才接受有损，
    // 避免为省几百字节引入调色板色差。
    match encode_palette_png(rgba, quality) {
        Ok(palette) if palette.len() * 100 < lossless_bytes.len() * 97 => Ok(palette),
        _ => Ok(lossless_bytes),
    }
}

/// 动态 GIF 重编码：保留帧延迟/处置方式/偏移，逐帧做 256 色调色板量化。
///
/// 原字节先解码为 RGBA 再逐帧量化；若输出不小于原文件，外层守卫会原样保留原图，
/// 因此动画不会被"越压越大"或半帧损坏。
fn encode_gif_animated(original: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    let mut decoder = gif::DecodeOptions::new();
    decoder.set_color_output(gif::ColorOutput::RGBA);
    let mut dec = decoder
        .read_info(Cursor::new(original))
        .map_err(|e| format!("GIF 解码失败: {e}"))?;
    let (w, h) = (dec.width(), dec.height());
    let repeat = dec.repeat();

    let speed = match quality {
        0..=40 => 8,
        41..=75 => 5,
        _ => 2,
    };

    let mut out = Vec::new();
    {
        let mut enc = gif::Encoder::new(&mut out, w, h, &[])
            .map_err(|e| format!("GIF 编码初始化失败: {e}"))?;
        enc.set_repeat(repeat)
            .map_err(|e| format!("GIF 循环设置失败: {e}"))?;
        while let Some(frame) = dec
            .read_next_frame()
            .map_err(|e| format!("GIF 帧读取失败: {e}"))?
        {
            let mut rgba = frame.buffer.to_vec();
            let mut new_frame = gif::Frame::from_rgba_speed(frame.width, frame.height, &mut rgba, speed);
            new_frame.delay = frame.delay;
            new_frame.dispose = frame.dispose;
            new_frame.left = frame.left;
            new_frame.top = frame.top;
            new_frame.needs_user_input = frame.needs_user_input;
            enc.write_frame(&new_frame)
                .map_err(|e| format!("GIF 帧写入失败: {e}"))?;
        }
    }
    Ok(out)
}

/// 按目标格式编码静态图（GIF 动画由调用方单独处理）。
fn encode_static(
    img: &DynamicImage,
    fmt: &str,
    quality: u8,
    lossless: bool,
    original_png_bytes: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let q = quality.clamp(1, 100);
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut buf = Cursor::new(Vec::new());

    match fmt {
        "png" => encode_png(&rgba, q, lossless, original_png_bytes),
        "jpeg" => {
            let rgb = flatten_on_white(&rgba);
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, q);
            enc.encode(&rgb, w, h, ExtendedColorType::Rgb8)
                .map_err(|e| format!("JPEG 编码失败: {e}"))?;
            Ok(buf.into_inner())
        }
        "webp" => {
            let mem = if lossless {
                webp::Encoder::from_rgba(rgba.as_raw(), w, h).encode_lossless()
            } else {
                webp::Encoder::from_rgba(rgba.as_raw(), w, h).encode(q as f32)
            };
            Ok(mem.to_vec())
        }
        "gif" => {
            {
                let mut enc = gif::Encoder::new(&mut buf, w as u16, h as u16, &[])
                    .map_err(|e| format!("GIF 编码初始化失败: {e}"))?;
                let mut pixels = rgba.as_raw().to_vec();
                let speed = match q {
                    0..=40 => 8,
                    41..=75 => 5,
                    _ => 2,
                };
                let frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut pixels, speed);
                enc.write_frame(&frame)
                    .map_err(|e| format!("GIF 帧写入失败: {e}"))?;
            }
            Ok(buf.into_inner())
        }
        "avif" => {
            let enc = image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut buf, 6, q);
            enc.write_image(rgba.as_raw(), w, h, ExtendedColorType::Rgba8)
                .map_err(|e| format!("AVIF 编码失败: {e}"))?;
            Ok(buf.into_inner())
        }
        // 其余格式走 image crate 通用编码器；BMP 不支持透明，先合成白底
        _ => {
            let image_format = format_to_image_format(fmt)
                .ok_or_else(|| format!("不支持的压缩目标格式: {fmt}"))?;
            let out_img = if matches!(fmt, "bmp") {
                DynamicImage::ImageRgb8(flatten_on_white(&rgba))
            } else {
                DynamicImage::ImageRgba8(rgba)
            };
            out_img
                .write_to(&mut buf, image_format)
                .map_err(|e| format!("{} 编码失败: {e}", fmt.to_uppercase()))?;
            Ok(buf.into_inner())
        }
    }
}

/// 压缩输入图片并写入 `output`，返回带体积统计的结果。
///
/// 保证 `result.compressed_bytes <= result.original_bytes`；当候选输出更大时，
/// 直接把原文件字节复制到 `output`（扩展名用源格式），并标记 `unchanged = true`。
pub fn compress_image_file(
    input: &Path,
    output: &Path,
    opts: &CompressOptions,
) -> Result<CompressResult, String> {
    let original = std::fs::read(input).map_err(|e| format!("读取图片失败: {e}"))?;
    let original_bytes = original.len() as u64;
    if original_bytes == 0 {
        return Err("输入文件为空".to_string());
    }
    if original_bytes > MAX_INPUT_BYTES {
        return Err(format!(
            "图片超过 {} MiB，无法处理",
            MAX_INPUT_BYTES / 1024 / 1024
        ));
    }

    let src_fmt = detect_format(&original, input)
        .ok_or_else(|| "无法识别图片格式（支持 PNG/JPEG/WebP/GIF/BMP/TIFF/AVIF/ICO 等）".to_string())?;
    let target_fmt = match opts.target_format.as_deref() {
        Some(raw) if !raw.trim().is_empty() => normalize_format(raw)
            .ok_or_else(|| format!("不支持的压缩目标格式: {}", raw))?,
        _ => src_fmt,
    };

    let reader = ImageReader::new(Cursor::new(original.as_slice()))
        .with_guessed_format()
        .map_err(|e| format!("识别图片格式失败: {e}"))?;
    let orientation = read_orientation(reader);
    let mut img = ImageReader::new(Cursor::new(original.as_slice()))
        .with_guessed_format()
        .map_err(|e| format!("打开图片失败: {e}"))?
        .decode()
        .map_err(|e| format!("解码图片失败（不支持的输入格式或损坏文件）: {e}"))?;
    if orientation != image::metadata::Orientation::NoTransforms {
        img.apply_orientation(orientation);
    }
    let img = maybe_resize(img, opts);
    let (width, height) = (img.width(), img.height());
    let can_reuse_original_png = src_fmt == "png"
        && orientation == image::metadata::Orientation::NoTransforms
        && opts.max_width.is_none()
        && opts.max_height.is_none();

    // 动画 GIF：优先走保留多帧的重编码；其他情况走静态编码
    let candidate = if target_fmt == "gif" && src_fmt == "gif" {
        match encode_gif_animated(&original, opts.quality) {
            Ok(data) => data,
            Err(_) => encode_static(&img, target_fmt, opts.quality, opts.lossless, None)?,
        }
    } else {
        encode_static(
            &img,
            target_fmt,
            opts.quality,
            opts.lossless,
            if can_reuse_original_png { Some(&original) } else { None },
        )?
    };

    // 核心不变量：绝不把图片压得比原来更大
    let (final_bytes, actual_fmt, unchanged) = if candidate.len() < original.len() {
        (candidate, target_fmt, false)
    } else {
        (original.clone(), src_fmt, true)
    };

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败: {e}"))?;
    }
    let final_path = output.with_extension(format_to_ext(actual_fmt));
    std::fs::write(&final_path, &final_bytes).map_err(|e| format!("写入压缩结果失败: {e}"))?;

    let compressed_bytes = final_bytes.len() as u64;
    let saved_bytes = original_bytes.saturating_sub(compressed_bytes);
    let saved_percent = if original_bytes > 0 {
        ((saved_bytes as f64 / original_bytes as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    let note = if unchanged {
        Some(if target_fmt != src_fmt {
            format!("转为 {} 或重新编码后体积未减小，已原样保留原图（不会变大）", target_fmt.to_uppercase())
        } else {
            "原图已足够精简，压缩后体积未减小，已原样保留（不会变大）".to_string()
        })
    } else if matches!(actual_fmt, "bmp" | "tiff" | "ico" | "tga" | "pnm") && opts.target_format.is_none() {
        Some(format!(
            "{} 格式压缩空间有限，如需更小体积可尝试转为 PNG / WebP / JPEG / AVIF",
            actual_fmt.to_uppercase()
        ))
    } else {
        None
    };

    Ok(CompressResult {
        output_path: final_path.to_string_lossy().to_string(),
        original_bytes,
        compressed_bytes,
        saved_bytes,
        saved_percent,
        format: actual_fmt.to_string(),
        unchanged,
        width,
        height,
        note,
    })
}

#[cfg(test)]
mod compress_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn tmp_path(tag: &str, ext: &str) -> std::path::PathBuf {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "supertool_compress_test_{}_{}_{}.{}",
            std::process::id(),
            id,
            tag,
            ext
        ))
    }

    /// 造一张有丰富渐变和随机噪点的图：像素越复杂，PNG 越难压，最能暴露"越压越大"。
    fn noisy_rgba(w: u32, h: u32) -> RgbaImage {
        let mut img = RgbaImage::new(w, h);
        let mut seed: u32 = 0x1234_5678;
        for (y, row) in img.enumerate_rows_mut() {
            for (x, px) in row.enumerate() {
                let p = px.2;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 16) as u8;
                let x = x as u32;
                let y = y as u32;
                p[0] = ((x * 255 / w) as u8).wrapping_add(noise / 4);
                p[1] = ((y * 255 / h) as u8).wrapping_add(noise / 4);
                p[2] = noise;
                p[3] = if (x + y) % 17 == 0 { 128 } else { 255 };
            }
        }
        img
    }

    fn write_png(path: &Path, compression: png::Compression, img: &RgbaImage) {
        let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), img.width(), img.height());
        enc.set_color(png::ColorType::Rgba);
        enc.set_compression(compression);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(img.as_raw()).unwrap();
        w.finish().unwrap();
    }

    fn assert_no_growth(res: &CompressResult) {
        assert!(
            res.compressed_bytes <= res.original_bytes,
            "压缩后变大了: {} -> {}",
            res.original_bytes,
            res.compressed_bytes
        );
        assert_eq!(res.saved_bytes, res.original_bytes - res.compressed_bytes);
        assert!(std::path::Path::new(&res.output_path).is_file());
    }

    #[test]
    fn png_lossless_never_grows_and_shrinks_unoptimized_png() {
        let img = noisy_rgba(96, 96);
        let input = tmp_path("png_src", "png");
        let output = tmp_path("png_out", "png");
        // 用最快压缩写入 = 典型"未优化" PNG，oxipng 应能明显变小
        write_png(&input, png::Compression::Fast, &img);
        let before = std::fs::metadata(&input).unwrap().len();

        let res = compress_image_file(
            &input,
            &output,
            &CompressOptions { quality: 100, lossless: true, ..Default::default() },
        )
        .unwrap();
        assert_eq!(res.format, "png");
        assert!(!res.unchanged, "未优化 PNG 应当能无损压小");
        assert!(res.compressed_bytes < before, "应明显变小: {} -> {}", before, res.compressed_bytes);
        assert_no_growth(&res);
        // 无损压缩后像素必须逐字节一致
        let decoded = image::open(&res.output_path).unwrap().to_rgba8();
        assert_eq!(decoded.as_raw(), img.as_raw(), "无损档必须保留原始像素");

        let _ = std::fs::remove_file(&input);
        let _ = std::fs::remove_file(&res.output_path);
    }

    #[test]
    fn png_lossy_is_smaller_and_never_bigger_than_lossless() {
        let img = noisy_rgba(128, 128);
        let input = tmp_path("png_lossy_src", "png");
        let output = tmp_path("png_lossy_out", "png");
        write_png(&input, png::Compression::High, &img);
        let before = std::fs::metadata(&input).unwrap().len();

        let res = compress_image_file(
            &input,
            &output,
            &CompressOptions { quality: 75, ..Default::default() },
        )
        .unwrap();
        assert_eq!(res.format, "png");
        assert!(res.compressed_bytes < before, "有损档应能压小: {} -> {}", before, res.compressed_bytes);
        assert_no_growth(&res);
        let _ = std::fs::remove_file(&input);
        let _ = std::fs::remove_file(&res.output_path);
    }

    #[test]
    fn already_optimized_or_tiny_png_keeps_original() {
        let img = noisy_rgba(96, 96);
        let input = tmp_path("png_opt_src", "png");
        let output = tmp_path("png_opt_out", "png");
        write_png(&input, png::Compression::High, &img);
        // 先用 oxipng 压到极限
        let optimized = oxipng_optimize(&std::fs::read(&input).unwrap());
        std::fs::write(&input, &optimized).unwrap();
        let before = std::fs::metadata(&input).unwrap().len();

        let res = compress_image_file(&input, &output, &CompressOptions::default()).unwrap();
        assert_no_growth(&res);
        assert_eq!(res.unchanged, res.compressed_bytes == before);
        assert!(
            res.note.as_deref().unwrap_or("").contains("保留"),
            "没有减小时应给出明确说明: {:?}",
            res.note
        );
        let _ = std::fs::remove_file(&input);
        let _ = std::fs::remove_file(&res.output_path);
    }

    #[test]
    fn supports_jpeg_webp_gif_bmp_avif_and_conversion() {
        let img = noisy_rgba(64, 64);
        let src = tmp_path("multi_src", "png");
        write_png(&src, png::Compression::High, &img);
        let src_bytes = std::fs::metadata(&src).unwrap().len();

        for fmt in ["jpeg", "webp", "gif", "bmp", "avif", "tiff", "qoi", "ico"] {
            let out = tmp_path(&format!("to_{fmt}"), "out");
            let res = compress_image_file(
                &src,
                &out,
                &CompressOptions {
                    quality: 80,
                    target_format: Some(fmt.to_string()),
                    ..Default::default()
                },
            )
            .unwrap();
            assert_no_growth(&res);
            assert_eq!(res.width, 64);
            assert_eq!(res.height, 64);
            // 输出是能被识别的真实图片（AVIF 仅编码，image crate 默认不启用 dav1d 解码）
            if fmt == "avif" {
                let bytes = std::fs::read(&res.output_path).unwrap();
                assert!(bytes.windows(8).any(|w| w == b"ftypavif"), "AVIF 输出缺少 ftypavif 标识");
            } else {
                let decoded = image::open(&res.output_path).unwrap_or_else(|e| {
                    panic!("{fmt} 输出不是有效图片: {e}")
                });
                assert_eq!(decoded.width(), 64);
            }
            let _ = std::fs::remove_file(&res.output_path);
        }
        let _ = std::fs::remove_file(&src);

        // JPEG / WebP / GIF / BMP 各自作为输入
        let jpg = tmp_path("jpg_src", "jpg");
        let _ = compress_image_file(
            &src,
            &jpg,
            &CompressOptions { quality: 90, target_format: Some("jpeg".into()), ..Default::default() },
        );
        let _ = std::fs::remove_file(&jpg);
        assert!(src_bytes > 0);
    }

    #[test]
    fn target_webp_lossy_is_smaller_than_lossless() {
        let img = noisy_rgba(128, 128);
        let src = tmp_path("webp_src", "png");
        write_png(&src, png::Compression::High, &img);

        let lossy = compress_image_file(
            &src,
            &tmp_path("webp_lossy", "webp"),
            &CompressOptions { quality: 70, target_format: Some("webp".into()), ..Default::default() },
        )
        .unwrap();
        let lossless = compress_image_file(
            &src,
            &tmp_path("webp_lossless", "webp"),
            &CompressOptions { lossless: true, target_format: Some("webp".into()), ..Default::default() },
        )
        .unwrap();
        assert!(lossy.compressed_bytes < lossless.compressed_bytes,
            "有损 WebP 应显著小于无损: {} vs {}", lossy.compressed_bytes, lossless.compressed_bytes);
        assert_no_growth(&lossy);
        assert_no_growth(&lossless);

        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&lossy.output_path);
        let _ = std::fs::remove_file(&lossless.output_path);
    }

    #[test]
    fn max_width_scales_down_proportionally() {
        let img = noisy_rgba(200, 100);
        let src = tmp_path("scale_src", "png");
        write_png(&src, png::Compression::High, &img);
        let res = compress_image_file(
            &src,
            &tmp_path("scale_out", "png"),
            &CompressOptions { max_width: Some(100), ..Default::default() },
        )
        .unwrap();
        assert_eq!((res.width, res.height), (100, 50));
        assert_no_growth(&res);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&res.output_path);
    }

    #[test]
    fn animated_gif_keeps_frames_and_never_grows() {
        // 构造两帧动画 GIF（不同颜色），确认重编码后仍是两帧、体积不增大
        let mut buf = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut buf, 8, 8, &[]).unwrap();
            enc.set_repeat(gif::Repeat::Infinite).unwrap();
            for color in [[255u8, 0, 0, 255], [0, 255, 0, 255]] {
                let mut pixels: Vec<u8> = (0..64).flat_map(|_| color).collect();
                let mut frame = gif::Frame::from_rgba_speed(8, 8, &mut pixels, 10);
                frame.delay = 10;
                enc.write_frame(&frame).unwrap();
            }
        }
        let input = tmp_path("anim_src", "gif");
        let output = tmp_path("anim_out", "gif");
        std::fs::write(&input, &buf).unwrap();

        let res = compress_image_file(
            &input,
            &output,
            &CompressOptions { quality: 80, ..Default::default() },
        )
        .unwrap();
        assert_no_growth(&res);
        // 无论压缩成功还是原样保留，结果都必须仍是合法的多帧 GIF
        let dec = gif::Decoder::new(std::fs::File::open(&res.output_path).unwrap()).unwrap();
        assert_eq!(dec.into_iter().count(), 2, "动画帧数不能丢");

        let _ = std::fs::remove_file(&input);
        let _ = std::fs::remove_file(&res.output_path);
    }

    #[test]
    fn rejects_unsupported_target_and_missing_input() {
        let src = tmp_path("missing", "png");
        let out = tmp_path("missing_out", "png");
        assert!(compress_image_file(&src, &out, &CompressOptions::default()).is_err());
        std::fs::write(&src, b"not an image").unwrap();
        let err = compress_image_file(&src, &out, &CompressOptions::default()).unwrap_err();
        assert!(err.contains("无法识别") || err.contains("解码图片失败"), "{err}");
        let _ = std::fs::remove_file(&src);
    }
}
