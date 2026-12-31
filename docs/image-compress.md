# 图片压缩引擎（2026-12-24）

## 位置

- 核心实现：`core/src/logic/image_compress.rs`（三端共用核心逻辑）
- Tauri 命令：`tauri/src/commands/image.rs` 的 `image_compress`（兼容旧签名）/ `image_compress_with_options`（完整参数），两者都只是薄壳
- 前端：`src/components/image/CompressPanel.vue` + `src/views/image/ImageProcessor.vue` 的「图片压缩」工具，统一走 `src/utils/tauri-api.ts`

## 核心不变量

1. **输出绝不比输入大**：所有格式先编码到内存 `Vec<u8>`，只有 `candidate.len() < original.len()` 才采用；否则把原始字节写到输出路径，标记 `unchanged=true` 并附中文说明。
2. **PNG 不靠重新编码**：
   - 无损档：源 PNG 且无需 EXIF 旋转/缩放时，把**原始 PNG 字节**直接交给 `oxipng`（deflate 重压缩 + 行过滤器 + 位深/调色板/灰度规约），像素逐字节不变，元数据完整保留。
   - 有损档（quality < 100 且未勾选仅无损）：`imagequant`（pngquant 同算法）量化到 ≤256 色，写索引色 PNG + tRNS 透明块，再过 oxipng；**与无损结果比大小，只取明显更小者**（至少小 3%），避免为了省几百字节引入色差。
3. **按文件头识别格式**（`image::guess_format`），扩展名只作兜底；EXIF 方向先修正再处理。
4. **透明保护**：JPEG / BMP 不支持 alpha，先把透明区域合成到白底再编码，避免透明变黑块。

## 支持格式

- 输入：PNG / JPEG / WebP / GIF（含动图）/ BMP / TIFF / ICO / QOI / TGA / PNM
- 输出：以上全部 + AVIF（`image` crate 的 `avif` feature 提供 ravif 编码；默认不启用 dav1d，故 AVIF 可作目标格式，但暂不作为输入解码）
- 动图 GIF：逐帧解码为 RGBA 后按质量量化重编码，保留帧延迟、处置方式、偏移与循环设置；体积没变小同样保留原图。

## 验证结果（真实文件，PNG 重点）

| 文件 | 原大小 | 无损 PNG | 有损 PNG (80%) | WebP (80%) |
| --- | ---: | ---: | ---: | ---: |
| docs/screenshots/dashboard.png | 300.9 KB | 232.1 KB (-22.6%) | 94.4 KB (-68.5%) | 107.3 KB (-64.2%) |
| docs/screenshots/servers.png | 261.6 KB | 193.4 KB (-26.1%) | 82.2 KB (-68.6%) | 80.0 KB (-69.4%) |
| tauri/icons/512x512.png | 30.4 KB | 26.2 KB (-13.7%) | 16.8 KB (-44.7%) | 6.5 KB (-78.5%) |
| tauri/icons/32x32.png | 1.5 KB | 1.4 KB (-5.4%) | 574 B (-61.9%) | 402 B (-73.3%) |
| 已 oxipng 压到极限的 PNG | — | 原样保留 | 原样保留 | — |

单测覆盖：无损像素逐字节一致、有损不劣于无损、已优化 PNG 保留原图、多格式互转、WebP 有损/无损差异、等比缩放、动图帧数保留、非法输入拒绝（`cargo test -p supertool-core --lib image_compress`）。

## 注意点

- Web 端不开放此命令：依赖本机 Rust 引擎与本地文件路径，界面里有明确守卫提示。
- `oxipng` preset 4 + `imagequant` 在 debug 构建下偏慢（release 构建会快一个数量级）；超大 PNG（>2MB）建议耐心等待。
- 若日后要支持 AVIF 输入解码，需给 `image` 启用 `avif-native`（dav1d C 库）。
