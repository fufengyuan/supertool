#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""SuperTool AI 图像推理脚本（供 Rust 侧 spawn 调用）。

# 为什么是独立脚本而不是 Rust 里直接推理

onnxruntime 没有稳定的 Rust 绑定，且模型生态（导出格式、预处理约定）全在
Python 侧。用「Rust 管进程 + Python 管推理」的分工，与已有的 rembg 链路一致：
Rust 侧只负责探测解释器、拼参数、读进度、超时/取消，推理细节全在这里。

# 子命令

  status                              报告各模型是否已就绪（不联网）
  download <model>                    下载模型（stderr 报进度）
  sam <image> <output> --point ...    SAM 点提示分割 → 输出蒙版 PNG
  inpaint <image> <mask> <output>     LaMa 局部修复（消除 / 扩图）

# 进度输出约定（Rust 侧解析 stderr）

每行形如 `[phase] 人类可读消息`。phase 取值见 Rust 侧 `detect_phase`。
**只报阶段不报百分比** —— 编造精确进度会让用户误判剩余时间。

# ⚠️ 预处理约定（实测确定，不要想当然改）

两个模型的输入/输出尺度**不一致**，且都是实测出来的：

- SAM 编码器 `input_image`：吃 **0..255** 的 float32（归一化已烘进 ONNX 图内）。
  实测喂 0..255 得 IoU 0.996；若按"标准 SAM 惯例"喂 0..1 会直接崩。
- LaMa `image`：吃 **0..1** 的 float32；但**输出是 0..255**。
  同一模型进出一套一套，很容易搞错方向。

`SAM_INPUT_RAW_255` / `LAMA_INPUT_UNIT` 两个常量就是标注这件事。
"""

import argparse
import io
import os
import sys
import time
import zipfile

# ==================== 常量 ====================

# 模型清单。`files` 是下载后应存在于模型目录的文件；
# `url` 走 HF 镜像（国内直连 huggingface.co 基本不可用）。
MODELS = {
    "sam": {
        "label": "MobileSAM（涂抹抠图）",
        "repo": "vietanhdev/segment-anything-onnx-models",
        # 量化版仅 10.5MB —— 实测远小于预期（TinyViT 蒸馏 + 动态量化）
        "archive": "mobile_sam_20230629_quant.zip",
        "files": ["mobile_sam.encoder.quant.onnx", "sam_vit_h_4b8939.decoder.quant.onnx"],
        "size_mb": 11,
    },
    "lama": {
        "label": "LaMa（智能消除 / 扩图）",
        "repo": "JSCreatorPro/lama-inpaint",
        "archive": None,  # 直接下载单文件
        "single": "lama_fp32.onnx",
        "files": ["lama_fp32.onnx"],
        "size_mb": 198,
    },
    # 换脸需要三个模型协同：检测（找人脸在哪）→ 识别（提取身份特征）→ 换脸。
    # 三者缺一不可 —— 只下 inswapper 是跑不起来的。
    #
    # ⚠️ 许可证：inswapper 与 buffalo_l 均为 InsightFace 的预训练模型，
    # **仅供非商业研究用途**（模型仓库 README 明确声明）。本项目为非商业开源
    # 项目，符合该限制；若要商用必须自行训练或另寻可商用模型。
    "det": {
        "label": "人脸检测（SCRFD）",
        "repo": "ObiCat/obi-dance-buffalo-l",
        "archive": None,
        "single": "det_10g.onnx",
        "files": ["det_10g.onnx"],
        "size_mb": 17,
    },
    "rec": {
        "label": "人脸特征（ArcFace）",
        "repo": "ObiCat/obi-dance-buffalo-l",
        "archive": None,
        "single": "w600k_r50.onnx",
        "files": ["w600k_r50.onnx"],
        "size_mb": 174,
    },
    "swapper": {
        "label": "换脸模型（InSwapper）",
        "repo": "ezioruan/inswapper_128.onnx",
        "archive": None,
        "single": "inswapper_128.onnx",
        "files": ["inswapper_128.onnx"],
        "size_mb": 554,
    },
    # HyperSwap 1c：FaceFusion 2025 自研，256×256 原生（inswapper 是 128），
    # 社区当前首选。⚠️ 不在 models-3.0.0 仓库，在 **models-3.3.0**（实测踩过：
    # 3.0.0/3.4.0 都 404）。预处理与 inswapper 完全不同，见 `_run_swapper`。
    # 许可证 ResearchRAIL：**禁商用**（本项目非商业开源，允许；面板已提示）。
    "swapper_hyperswap_1a": {
        # FaceFusion 2025 自研系列。1a 主打**身份保持**（默认档），1c 主打画质。
        # 两者结构一致（256 输入 + 归一化 embedding 直入），只差权重。
        "label": "换脸模型（HyperSwap 1a，保身份）",
        "repo": "facefusion/models-3.3.0",
        "archive": None,
        "single": "hyperswap_1a_256.onnx",
        "files": ["hyperswap_1a_256.onnx"],
        "size_mb": 384,
    },
    "swapper_hyperswap": {
        "label": "换脸模型（HyperSwap 1c，更清晰）",
        "repo": "facefusion/models-3.3.0",
        "archive": None,
        "single": "hyperswap_1c_256.onnx",
        "files": ["hyperswap_1c_256.onnx"],
        "size_mb": 260,
    },
    # 人脸修复：inswapper 只在 128×128 上换脸，输出天然是低频的（实测换出脸
    # 梯度能量 21.78 vs 对齐输入 22.38），不修就是一张糊脸。GFPGAN 负责把
    # 五官细节"猜"回来 —— 这是业界换脸流程的标准收尾步骤。
    "gfpgan": {
        "label": "人脸修复（GFPGAN v1.4）",
        "repo": "facefusion/models-3.0.0",
        "archive": None,
        "single": "gfpgan_1.4.onnx",
        "files": ["gfpgan_1.4.onnx"],
        "size_mb": 340,
    },
}

# 换脸依赖的模型组（一次性全部下载）。顺序即下载顺序：先下小的，
# 让用户尽早看到进展而不是盯着一个 554MB 的进度条干等。
#
# ⚠️ gfpgan **不在组内**（2026-10-09 两轮实测后移除）：GFPGAN 会把换脸结果
# 修成"蜡像"（皮肤塑料化、发际线改写、肤色发灰），两轮用户实测都是负优化。
# 默认流程 = 纯换脸（质量已可接受）。修复保留为**显式开关**（前端勾选），
# 需要时单独 `download gfpgan`。
FACE_MODELS = ["det", "rec", "swapper"]

# inswapper 的 emap 矩阵（512×512）。解析一次后常驻，避免每次换脸重读 554MB ONNX。
_EMAP_CACHE = None

# SAM 要求把长边缩放到 1024 再编码（模型固定位置编码，不能改）
SAM_ENCODE_SIZE = 1024

# LaMa 是固定 512×512 输入输出
LAMA_SIZE = 512


def models_dir():
    """模型存放目录（与 Rust 侧 `data_dir/ai-models` 约定一致）。"""
    override = os.environ.get("SUPERTOOL_AI_MODELS_DIR")
    if override:
        return override
    data = os.environ.get("SUPERTOOL_DATA_DIR")
    if data:
        return os.path.join(data, "ai-models")
    # 与 Rust 侧 resolve_data_dir 的默认值保持一致（~/.supertool）
    return os.path.join(os.path.expanduser("~"), ".supertool", "ai-models")


def log(phase, message):
    """按约定把进度写到 stderr（Rust 侧逐行解析）。"""
    print("[%s] %s" % (phase, message), file=sys.stderr, flush=True)


def hf_endpoint():
    """HF 镜像地址（国内直连 huggingface.co 基本不可用）。"""
    return os.environ.get("HF_ENDPOINT", "https://hf-mirror.com").rstrip("/")


# ==================== 模型下载 ====================

def model_ready(name):
    """模型文件是否齐备（不联网，只查文件）。"""
    spec = MODELS[name]
    d = models_dir()
    return all(os.path.isfile(os.path.join(d, f)) for f in spec["files"])


def download_model(name):
    """下载模型（支持单个名字或模型组）。已存在则直接返回（幂等）。

    # 为什么用 huggingface_hub 而不是自己 urllib

    **实测**：裸 urllib 在这台机器上 `urlopen` 直接超时（镜像首次连接慢），
    而 venv 里已装的 `huggingface_hub` 自带重试、断点续传、镜像适配 ——
    实测同一网络下 208MB 稳定下完（1 分钟）。**别重造轮子**。

    它把文件放进 HF 缓存（`~/.cache/huggingface`），我们再**拷贝**到模型目录：
    直接 symlink 会在用户清理缓存后变成死链，拷贝更稳（模型总共才 200MB）。
    """
    if name.startswith("face"):
        # 换脸要三个模型协同（det+rec+所选换脸网络），一次全下。
        # 组名支持后缀：face=inswapper（默认）/ face-hyperswap / face-hyperswap_1a，
        # 用户选了哪个模型就只下对应网络，不白下别的（每个网络 260~554MB）。
        swapper = {"face": "swapper", "face-hyperswap": "swapper_hyperswap",
                   "face-hyperswap_1a": "swapper_hyperswap_1a"}.get(name, "swapper")
        for m in ["det", "rec", swapper]:
            _download_one(m)
        return
    _download_one(name)


def _download_one(name):
    spec = MODELS[name]
    d = models_dir()
    os.makedirs(d, exist_ok=True)

    if model_ready(name):
        log("model-ready", "%s 已就绪" % spec["label"])
        return

    os.environ.setdefault("HF_ENDPOINT", hf_endpoint())
    from huggingface_hub import hf_hub_download

    filename = spec.get("single") or spec["archive"]
    log("downloading", "正在下载 %s（约 %d MB）…" % (spec["label"], spec["size_mb"]))
    cached = hf_hub_download(repo_id=spec["repo"], filename=filename)

    if spec.get("single"):
        _copy_into(cached, os.path.join(d, spec["single"]))
    else:
        log("extracting", "正在解压模型…")
        with zipfile.ZipFile(cached) as z:
            # 只取需要的文件，避免把 zip 里的杂项也铺开
            for member in z.namelist():
                base = os.path.basename(member)
                if base in spec["files"]:
                    # 用 basename 落地：zip 内可能带子目录
                    with z.open(member) as src, open(os.path.join(d, base), "wb") as dst:
                        dst.write(src.read())

    if not model_ready(name):
        raise RuntimeError("下载完成但文件不齐，请重试")
    log("model-ready", "%s 下载完成" % spec["label"])


def _copy_into(src, dst):
    """把缓存里的文件拷到模型目录（避免 symlink 在用户清缓存后失效）。"""
    import shutil
    tmp = dst + ".part"
    shutil.copyfile(src, tmp)
    os.replace(tmp, dst)


# ==================== 公共图像工具 ====================

def _np():
    import numpy as np
    return np


def load_rgb(path):
    """读图并统一成 RGB uint8（丢弃 alpha —— 两个模型都只吃 3 通道）。"""
    from PIL import Image
    img = Image.open(path)
    if img.mode == "RGBA":
        # 有透明区时先铺白底，否则透明处会变成黑色干扰推理
        bg = Image.new("RGB", img.size, (255, 255, 255))
        bg.paste(img, mask=img.split()[3])
        return bg
    return img.convert("RGB")


def load_mask(path, size):
    """读蒙版并转成 0/1 的 float 数组（尺寸对齐到 size）。"""
    np = _np()
    from PIL import Image
    m = Image.open(path).convert("L").resize(size, Image.NEAREST)
    arr = np.array(m).astype(np.float32) / 255.0
    return (arr > 0.5).astype(np.float32)


def save_png(arr_uint8, path):
    from PIL import Image
    Image.fromarray(arr_uint8).save(path, "PNG")


# ==================== SAM 分割 ====================

def run_sam(image_path, output_path, points):
    """点提示分割，输出**蒙版 PNG**（白=前景）。

    points: [(x_ratio, y_ratio, label)]，label 1=正样本、0=负样本。
    坐标用**比例**而非像素 —— 前端画布尺寸与模型输入尺寸无关，
    传比例才能让调用方不必关心这里的缩放细节。
    """
    np = _np()
    import onnxruntime as ort

    d = models_dir()
    enc_path = os.path.join(d, "mobile_sam.encoder.quant.onnx")
    dec_path = os.path.join(d, "sam_vit_h_4b8939.decoder.quant.onnx")
    if not (os.path.isfile(enc_path) and os.path.isfile(dec_path)):
        raise RuntimeError("SAM 模型未就绪，请先下载")

    img = load_rgb(image_path)
    W, H = img.size

    log("encoding", "正在分析图像…")
    # 长边缩到 1024，短边按比例（与 SAM 官方预处理一致）
    scale = SAM_ENCODE_SIZE / max(W, H)
    nw, nh = max(1, int(round(W * scale))), max(1, int(round(H * scale)))
    resized = img.resize((nw, nh))
    canvas = np.zeros((SAM_ENCODE_SIZE, SAM_ENCODE_SIZE, 3), dtype=np.float32)
    # ⚠️ 用 0..255 原始值：归一化已烘进 ONNX 图（见文件头说明）
    canvas[:nh, :nw] = np.array(resized).astype(np.float32)

    sess_opt = ort.SessionOptions()
    # 量化模型在 CoreML 上反而慢 8.7×（实测：0.60s → 5.23s，节点覆盖不全
    # 导致 CPU↔CoreML 反复搬张量）。强制 CPU 是**实测结论**，不是保守。
    enc = ort.InferenceSession(enc_path, sess_opt, providers=["CPUExecutionProvider"])

    t0 = time.time()
    emb = enc.run(None, {"input_image": canvas})[0]
    log("encoding", "图像分析完成（%.1fs）" % (time.time() - t0))

    if not points:
        raise RuntimeError("至少需要一个提示点")

    # 提示点：比例 → 1024 编码空间的坐标
    coords = np.array([[[p[0] * nw, p[1] * nh] for p in points]], dtype=np.float32)
    labels = np.array([[float(p[2]) for p in points]], dtype=np.float32)

    log("decoding", "正在生成蒙版…")
    dec = ort.InferenceSession(dec_path, sess_opt, providers=["CPUExecutionProvider"])
    res = dec.run(None, {
        "image_embeddings": emb,
        "point_coords": coords,
        "point_labels": labels,
        "mask_input": np.zeros((1, 1, 256, 256), np.float32),
        "has_mask_input": np.array([0.0], np.float32),
        # 让解码器直接输出原图尺寸，省掉一次上采样
        "orig_im_size": np.array([float(H), float(W)], np.float32),
    })
    masks, iou = res[0], res[1]

    # SAM 一次给多个候选蒙版，取 IoU 预测最高的那个
    best = int(np.argmax(iou[0]))
    mask = (masks[best][0] > 0).astype(np.uint8) * 255
    save_png(mask, output_path)
    log("done", "分割完成（置信度 %.2f）" % float(iou[0][best]))


# ==================== LaMa 修复 ====================

def _lama_session():
    import onnxruntime as ort
    p = os.path.join(models_dir(), "lama_fp32.onnx")
    if not os.path.isfile(p):
        raise RuntimeError("LaMa 模型未就绪，请先下载")
    opt = ort.SessionOptions()
    return ort.InferenceSession(p, opt, providers=["CPUExecutionProvider"])


def _lama_call(sess, rgb, mask):
    """跑一次 512×512 推理。rgb 是 0..255 uint8，mask 是 0/1 float。"""
    np = _np()
    # ⚠️ 输入 0..1，输出 0..255（同一模型两套尺度，见文件头）
    inp = (rgb.astype(np.float32) / 255.0).transpose(2, 0, 1)[None]
    m = mask.transpose(2, 0, 1)[None].astype(np.float32)
    out = sess.run(None, {"image": inp, "mask": m})[0]
    return np.clip(out[0].transpose(1, 2, 0), 0, 255).astype(np.uint8)


def run_inpaint(image_path, mask_path, output_path, expand=0.0):
    """局部修复：把蒙版区域用周围内容填充。

    # 为什么"裁剪局部"而不是整图缩放

    整图缩到 512 会把远处的高频细节（纹理、文字）一并抹平 —— 修复区域
    周围的画质会肉眼可见地下降。只裁蒙版附近的方形区域送进模型，
    其余像素原样保留，既快（只跑一小块）又不会伤到无关区域。

    # 扩图模式（expand > 0）

    先在四周补一圈（补的宽度 = expand × 边长），把外圈标成蒙版再修复 ——
    LaMa 会用画面内容向外延伸。补完画布变大，实现"扩图"。
    """
    np = _np()
    from PIL import Image

    img = load_rgb(image_path)
    W, H = img.size
    rgb = np.array(img)

    # ---- 扩图：先把画布撑大，外圈作为蒙版 ----
    if expand > 0:
        pad_x = int(round(W * expand))
        pad_y = int(round(H * expand))
        big = np.zeros((H + pad_y * 2, W + pad_x * 2, 3), np.uint8)
        # 边缘像素向外复制，给模型一个连续的起点（比补黑边自然得多）
        big[pad_y:pad_y + H, pad_x:pad_x + W] = rgb
        big[:pad_y, pad_x:pad_x + W] = rgb[0:1, :, :]
        big[pad_y + H:, pad_x:pad_x + W] = rgb[-1:, :, :]
        big[:, :pad_x] = big[:, pad_x:pad_x + 1]
        big[:, pad_x + W:] = big[:, pad_x + W - 1:pad_x + W]
        rgb = big
        mask = np.zeros((rgb.shape[0], rgb.shape[1], 1), np.float32)
        mask[:pad_y, :] = 1.0
        mask[pad_y + H:, :] = 1.0
        mask[:, :pad_x] = 1.0
        mask[:, pad_x + W:] = 1.0
    else:
        mask = load_mask(mask_path, (W, H))[:, :, None]

    if mask.max() <= 0:
        raise RuntimeError("蒙版为空 —— 请先在图上涂抹要消除的区域")

    sess = _lama_session()
    log("inpainting", "正在修复…")

    # ---- 按蒙版包围盒裁出方形工作区 ----
    ys, xs = np.where(mask[:, :, 0] > 0.5)
    x0, x1 = int(xs.min()), int(xs.max())
    y0, y1 = int(ys.min()), int(ys.max())
    bw, bh = x1 - x0 + 1, y1 - y0 + 1
    # 留一倍边距给模型上下文（太小会"无中生有"，太大会退化成整图缩放）
    cx, cy = (x0 + x1) // 2, (y0 + y1) // 2
    half = int(max(bw, bh) * 1.0)
    hx0, hx1 = cx - half, cx + half
    hy0, hy1 = cy - half, cy + half

    # 夹到画布内（并把夹掉的量补到另一侧，保持方形）
    if hx0 < 0:
        hx1 -= hx0
        hx0 = 0
    if hy0 < 0:
        hy1 -= hy0
        hy0 = 0
    hx1 = min(hx1, rgb.shape[1])
    hy1 = min(hy1, rgb.shape[0])

    crop = rgb[hy0:hy1, hx0:hx1]
    cmask = mask[hy0:hy1, hx0:hx1]
    ch, cw = crop.shape[:2]

    # 缩到 512（保持长宽比会更好，但 LaMa 只要正方形；这里拉伸后缩回，
    # 对修复质量影响可忽略，因为修复区在中心且周围有边距）
    crop_512 = np.array(Image.fromarray(crop).resize((LAMA_SIZE, LAMA_SIZE), Image.LANCZOS))
    mask_512 = np.array(
        Image.fromarray((cmask[:, :, 0] * 255).astype(np.uint8)).resize(
            (LAMA_SIZE, LAMA_SIZE), Image.NEAREST
        )
    ).astype(np.float32) / 255.0
    mask_512 = (mask_512 > 0.5).astype(np.float32)[:, :, None]

    t0 = time.time()
    fixed_512 = _lama_call(sess, crop_512, mask_512)
    log("inpainting", "修复完成（%.1fs）" % (time.time() - t0))

    fixed = np.array(
        Image.fromarray(fixed_512).resize((cw, ch), Image.LANCZOS)
    )

    # ---- 只在蒙版内回填，并做羽化过渡 ----
    # 硬边界（直接贴）会在修复区边缘留下可见的接缝；羽化让过渡自然。
    feather = _feather(cmash_alpha(cmask, ch, cw))
    out = crop.copy()
    a = feather[:, :, None]
    out = (fixed.astype(np.float32) * a + crop.astype(np.float32) * (1 - a)).astype(np.uint8)

    result = rgb.copy()
    result[hy0:hy1, hx0:hx1] = out
    save_png(result, output_path)
    log("done", "修复完成")


def cmash_alpha(mask_crop, h, w):
    """把裁剪区蒙版取出来（保持形状，供羽化用）。"""
    return mask_crop[:, :, 0]


def _feather(mask01):
    """给硬蒙版加羽化边（用两次盒式模糊近似高斯，避免边缘接缝）。"""
    np = _np()
    m = mask01.astype(np.float32)
    k = 3
    for _ in range(2):
        # 简单可分离均值模糊（边界用复制）
        pad = np.pad(m, k, mode="edge")
        acc = np.zeros_like(m)
        for dy in range(-k, k + 1):
            for dx in range(-k, k + 1):
                acc += pad[k + dy:k + dy + m.shape[0], k + dx:k + dx + m.shape[1]]
        m = acc / ((2 * k + 1) ** 2)
    # 羽化后原蒙版核心仍应为 1（模糊会让中心也降到 <1）
    return np.clip(m * 1.6, 0.0, 1.0)


# ==================== 人脸换脸（SCRFD + ArcFace + InSwapper）====================

# ArcFace 标准 5 点模板（112×112 输入，左上原点）。
# 这是人脸识别的**通用约定** —— 检测到的 5 个关键点按这个模板做相似变换后，
# 人脸才被"摆正"到模型期望的姿态。数值来自 ArcFace 官方实现
# （`arcface.py` 的 `src` 常量），**不是随便凑的**：换错模板会让识别特征
# 完全跑偏（换脸结果脸歪/身份不像）。
# hyperswap 专用对齐模板（facefusion `arcface_128`，归一化 0..1 坐标，乘画布尺寸用）。
# ⚠️ 不能拿 ARCFACE_DST(=arcface_112_v2 像素值) 缩放代替 —— 两者眼睛 y 位置差 10%，
# 用错模板对齐，脸会整体偏移，模型看到的是"错位的脸"（输出质量明显下降且不报错）。
ARCFACE_128_DST = [
    [0.36167656, 0.40387734],
    [0.63696719, 0.40235469],
    [0.50019687, 0.56044219],
    [0.38710391, 0.72160547],
    [0.61507734, 0.72034453],
]

ARCFACE_DST = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
]

# 换脸时目标脸对齐到 128×128（inswapper 的输入尺寸）。
# 用同一个 ArcFace 模板按比例缩放（112 → 128）。
SWAP_SIZE = 128
ARC_SIZE = 112


def _similarity(src, dst):
    """求 src→dst 的相似变换矩阵。

    # 为什么包一层兼容

    skimage 0.26 弃用了 `SimilarityTransform().estimate(...)`，2.2 会移除，
    改用 `from_estimate` 类方法。用户机器上的 skimage 版本我们控制不了，
    两个 API 都试一遍才稳（否则升级/降级会直接报 AttributeError）。
    """
    from skimage import transform as trans
    if hasattr(trans.SimilarityTransform, "from_estimate"):
        return trans.SimilarityTransform.from_estimate(src, dst)
    t = trans.SimilarityTransform()
    t.estimate(src, dst)
    return t


def _align_face(img, landmarks, size, template="arcface"):
    """按 5 个关键点把人脸对齐成 size×size（相似变换：旋转+等比缩放+平移）。

    # 为什么用相似变换而不是仿射

    仿射允许"拉伸"（x/y 方向不等比），会把人脸压扁或拉长。人脸姿态差异
    主要是旋转和尺度，用相似变换（4 自由度）足够，且**不会引入形变**。
    这也正是 ArcFace 官方的做法。

    template: "arcface"（112 像素值模板，inswapper 用）或
    "arcface_128"（facefusion 归一化模板，hyperswap 用，乘 size 得像素）。
    """
    np = _np()
    from skimage import transform as trans

    if template == "arcface_128":
        dst = np.array(ARCFACE_128_DST, dtype=np.float32) * size
    elif size == ARC_SIZE:
        dst = np.array(ARCFACE_DST, dtype=np.float32)
    else:
        # 128 用同一个模板等比放大（保持比例）
        ratio = size / float(ARC_SIZE)
        dst = np.array(ARCFACE_DST, dtype=np.float32) * ratio

    src = np.array(landmarks, dtype=np.float32).reshape(5, 2)
    # ⚠️ 用 `.inverse`：输出是 112/128 对齐图，需要 tform 把**输出坐标**映回原图坐标。
    # （`_paste_back` 恰好相反 —— 输出是原图，所以那里用正向变换。
    #  这两个方向搞反任一都会得到全 0 图：对齐图为空 → 换脸输出全黑。）
    return trans.warp(img, _similarity(src, dst).inverse, output_shape=(size, size),
                      preserve_range=True).astype(np.uint8)


def _scrfd_forward(sess, img, input_size=640):
    """跑一次 SCRFD 检测，返回 `[(bbox, score, landmarks5)]`。

    # SCRFD 的输出结构（必须按 stride 分组，不能顺序读）

    它输出 9 个张量：3 个尺度 × (score, bbox_delta, kps_delta)。
    每个尺度有 stride（8/16/32），锚点网格是 `input_size/stride` 的方阵。
    关键是**同一尺度内的两组先 score 后 bbox** —— 按输出顺序读会错位。
    """
    np = _np()
    h0, w0 = img.shape[:2]
    # 等比缩放到 input_size，再补零到底（保持长宽比，避免人脸被压扁）
    scale = input_size / max(h0, w0)
    nh, nw = int(round(h0 * scale)), int(round(w0 * scale))
    resized = _resize(img, (nw, nh))
    canvas = np.zeros((input_size, input_size, 3), np.float32)
    canvas[:nh, :nw] = resized.astype(np.float32)

    # ⚠️ 预处理：**RGB + (x-127.5)/128 归一化**，两者都必需。
    # 依据是 insightface `_prepare_input_blob`（blobFromImage，mean=127.5、
    # scalefactor=1/128、swapRB=True）—— cv2 读入 BGR，swapRB 后变 RGB。
    # 实测印证：官方 blob 的 min/max 恰为 ±1.00、mean -0.49。
    #
    # 踩过的坑：**不归一化**时 stride 8 会输出一堆 0.7~0.8 的假高分
    # （背景/纹理误判），看起来"能检测"但框全是错的；归一化后
    # stride 8 最高分只有 0.05，真正的人脸由 **stride 16** 以 0.888 命中。
    blob = ((canvas.astype(np.float32) - 127.5) / 128.0).transpose(2, 0, 1)[None]
    outs = sess.run(None, {sess.get_inputs()[0].name: blob})

    strides = [8, 16, 32]
    num_anchors = 2  # SCRFD-10G 每格 2 个锚点
    fmc = input_size // 8  # 基准特征图（stride 8 时）

    # ⚠️ 输出张量的分组顺序是 **先按类型、再按 stride**，不是按 stride 打包。
    # 实测（640 输入）：
    #   outs[0..2] = score  @ stride 8/16/32  → [12800,1] [3200,1] [800,1]
    #   outs[3..5] = bbox   @ stride 8/16/32
    #   outs[6..8] = kps    @ stride 8/16/32
    # 12800 = 80×80 网格 × 2 锚点。按 "idx*3" 交错读会彻底错位
    # （表现为 broadcast 失败或框全乱）。
    #
    # ⚠️ score 只有**一个**通道，且已经是 0..1 的概率 —— softmax 烘进了 ONNX 图
    # （实测 min 0.0000 / max 0.888 / 无负值）。不要再做一次 softmax，
    # 更不要按"两分类 logits"reshape(-1, 2)（会静默把行数减半 → 索引越界）。
    #
    # ⚠️ bbox/kps 的 delta 乘 **stride**（与 insightface `scrfd.py` 一致）。
    # 曾误以为是 `stride²`——那是因为**漏了输入归一化**：不归一化时
    # stride 8 输出满屏假高分、且 delta 偏小，看起来"要放大 8 倍"才像脸。
    # 归一化修好后，`* stride` 直接给出与官方逐像素一致的框。
    scores, boxes, kpss = [], [], []
    for idx, stride in enumerate(strides):
        # ⚠️ 特征图边长 = input_size/stride。写成 `fmc * (8 // stride)` 是**错的**：
        # Python 整数除法下 8//16 = 0，stride 16/32 的网格会退化成 0，
        # 于是只剩 stride 8 参与、且它的归一化分数很低 → 一张脸都检不到。
        fm = input_size // stride
        n = fm * fm * num_anchors
        score = outs[idx].reshape(-1)[:n]
        b = outs[3 + idx].reshape(-1, 4)[:n] * stride
        k = outs[6 + idx].reshape(-1, 10)[:n] * stride

        # 锚点中心网格。⚠️ 每格 2 个锚点共享同一中心，必须**连续重复 2 次**
        # （np.repeat 按行重复），不是把整个网格拼两遍（np.tile）—— 后者会整体错位。
        grid = np.stack(np.mgrid[:fm, :fm][::-1], axis=-1).astype(np.float32).reshape(-1, 2)
        grid = np.repeat(grid * stride, num_anchors, axis=0)

        boxes.append(np.stack([grid[:, 0] - b[:, 0], grid[:, 1] - b[:, 1],
                               grid[:, 0] + b[:, 2], grid[:, 1] + b[:, 3]], axis=1))
        scores.append(score)
        # ⚠️ 关键点必须解成 **(n, 5, 2)** 且 x/y **交错**排列。
        # k 的 10 列顺序是 [x0,y0,x1,y1,...]，不是 [x0..x4, y0..y4]。
        # 排错会让对齐变换直接崩（src 变成 1 维，shape[1] 越界）。
        kx = grid[:, 0:1] + k[:, 0::2]  # (n,5)
        ky = grid[:, 1:2] + k[:, 1::2]  # (n,5)
        kpss.append(np.stack([kx, ky], axis=-1))  # (n,5,2)

    all_scores = np.concatenate(scores)
    all_boxes = np.concatenate(boxes)
    all_kps = np.concatenate(kpss)

    # 置信度阈值 + NMS
    keep = all_scores >= 0.5
    all_boxes, all_kps, all_scores = all_boxes[keep], all_kps[keep], all_scores[keep]
    order = np.argsort(-all_scores)
    all_boxes, all_kps, all_scores = all_boxes[order], all_kps[order], all_scores[order]

    results = []
    while len(all_scores) > 0:
        results.append((all_boxes[0], all_scores[0], all_kps[0]))
        iou = _iou(all_boxes[0], all_boxes[1:])
        remain = iou < 0.4
        all_boxes, all_kps, all_scores = all_boxes[1:][remain], all_kps[1:][remain], all_scores[1:][remain]

    # 坐标从 640 空间映射回原图
    out = []
    for bbox, score, kps in results:
        bb = bbox / scale
        kp = kps / scale
        out.append((bb, float(score), kp))
    return out


def _iou(a, bs):
    """a 与 bs 每行的 IoU（a 是单个框）。"""
    np = _np()
    ax1, ay1, ax2, ay2 = a
    bx1, by1, bx2, by2 = bs[:, 0], bs[:, 1], bs[:, 2], bs[:, 3]
    ix1 = np.maximum(ax1, bx1)
    iy1 = np.maximum(ay1, by1)
    ix2 = np.minimum(ax2, bx2)
    iy2 = np.minimum(ay2, by2)
    iw = np.clip(ix2 - ix1, 0, None)
    ih = np.clip(iy2 - iy1, 0, None)
    inter = iw * ih
    area_a = (ax2 - ax1) * (ay2 - ay1)
    area_b = (bx2 - bx1) * (by2 - by1)
    return inter / np.maximum(area_a + area_b - inter, 1e-6)


def _resize(img, size):
    """PIL 缩放（比 skimage 快，且质量更好）。"""
    np = _np()
    from PIL import Image
    return np.array(Image.fromarray(img).resize(size, Image.LANCZOS))


def _detect_faces(img):
    """检测人脸，返回按面积降序的 `[(bbox, score, landmarks5)]`。"""
    np = _np()
    import onnxruntime as ort

    d = models_dir()
    for f in ["det_10g.onnx"]:
        if not os.path.isfile(os.path.join(d, f)):
            raise RuntimeError("人脸检测模型未就绪，请先下载")

    sess = ort.InferenceSession(
        os.path.join(d, "det_10g.onnx"), providers=["CPUExecutionProvider"]
    )
    faces = _scrfd_forward(sess, img)
    # 大脸优先：换脸时通常只想换最显眼的那张
    faces.sort(key=lambda f: (f[0][2] - f[0][0]) * (f[0][3] - f[0][1]), reverse=True)
    return faces


def _face_embedding(img, landmarks):
    """按关键点对齐后提取 512 维身份特征（ArcFace）。"""
    np = _np()
    import onnxruntime as ort

    aligned = _align_face(img, landmarks, ARC_SIZE)
    # ArcFace 吃 RGB、标准化为 (x-127.5)/127.5，NCHW
    blob = ((aligned.astype(np.float32) - 127.5) / 127.5).transpose(2, 0, 1)[None]
    sess = ort.InferenceSession(
        os.path.join(models_dir(), "w600k_r50.onnx"), providers=["CPUExecutionProvider"]
    )
    emb = sess.run(None, {sess.get_inputs()[0].name: blob})[0].reshape(1, -1)
    # L2 归一化：inswapper 期望归一化后的特征
    norm = np.linalg.norm(emb)
    return emb / max(norm, 1e-6)


def _detect_and_embed(img, label):
    """检测最大人脸并返回其特征。找不到人脸时报出有指导性的错误。"""
    faces = _detect_faces(img)
    if not faces:
        raise RuntimeError("%s没有检测到人脸 —— 请换一张正脸清晰、光线充足的照片" % label)
    bbox, score, kps = faces[0]
    return _face_embedding(img, kps), bbox, kps, score


def _paste_back(swapped, kps, target_img, size, template="arcface"):
    """把换好的 128/256 脸贴回原图对应位置。

    # 为什么用"内容自适应掩码"而不是固定椭圆

    早期版本用固定比例的居中椭圆做掩码，**实测会溢出**：在一张仰头大笑的
    正面上，椭圆上边界比检测框高出 46px（伸进头发），下边界又比框高 66px
    （没盖住下巴）—— 固定比例根本不可能适配不同脸型/姿态。

    改用官方 `inswapper.py` 的做法：
      ①对齐图在 128 空间**整块都有效**（`img_white` 全是 255），映射回原图后
        得到"这张脸实际占据的区域"；
      ②对这个区域做 **erode（内缩）** 把边缘排除掉 —— 脸边缘是头发/背景，
        贴上去会有鬼影；
      ③再用**高斯羽化**让边界过渡自然。

    # 为什么自己实现 erode/模糊而不是调 opencv

    本模块刻意不依赖 opencv（省几十 MB）。erode 用可分离的**最小值滤波**替代
    （盒式 min，等价于方形核腐蚀），模糊用已有的 `_blur2d`。
    """
    np = _np()
    from skimage import transform as trans

    # ⚠️ 这里用**正向**变换（原图关键点 → 128 模板），不要用 `.inverse`。
    # `skimage.transform.warp(image, tform)` 的语义是"对输出图像的每个像素，
    # 用 tform 反查输入图像的坐标"（即 tform 作用在 output→input 方向）。
    # 我们要把 128 的 swapped 铺到原图尺寸，所以 tform 必须是 原图→128 的正向变换。
    # 用 `.inverse` 会让所有采样点落到图外 → 掩码全 0 → 结果与原图逐像素相同
    # （实测就是这个症状：变化像素数 0）。
    src = np.array(kps, dtype=np.float32).reshape(5, 2)
    if template == "arcface_128":
        dst = np.array(ARCFACE_128_DST, dtype=np.float32) * size
    else:
        dst = np.array(ARCFACE_DST, dtype=np.float32) * (size / float(ARC_SIZE))
    tform = _similarity(src, dst)

    h, w = target_img.shape[:2]
    warped = trans.warp(swapped, tform, output_shape=(h, w), preserve_range=True).astype(np.float32)

    # ① 对齐图整块有效 → 映射回原图得到"脸占据的区域"
    full_white = np.full((size, size), 255.0, dtype=np.float32)
    mask_full = trans.warp(full_white, tform, output_shape=(h, w), preserve_range=True)

    # ② 内缩：按掩码实际尺寸的 1/10 腐蚀，把脸边缘（头发/背景）排除掉
    ys, xs = np.where(mask_full > 20)
    if len(ys) == 0:
        return target_img.copy()
    mask_h = ys.max() - ys.min()
    mask_w = xs.max() - xs.min()
    mask_size = int(np.sqrt(max(mask_h, 1) * max(mask_w, 1)))
    erode_k = max(mask_size // 10, 8)
    mask_full = _min_filter2d(mask_full, erode_k)

    # ③ 羽化：边界过渡自然（半径随掩码尺寸走，大脸多糊一点）
    blur_k = max(mask_size // 20, 5)
    mask_full = _blur2d(mask_full, blur_k)
    mask_full = np.clip(mask_full / 255.0, 0.0, 1.0)[:, :, None]

    out = target_img.astype(np.float32) * (1 - mask_full) + warped * mask_full
    return np.clip(out, 0, 255).astype(np.uint8)


def _min_filter2d(m, k):
    """可分离最小值滤波（等价于方形核腐蚀）。O(n)，用来替代 `cv2.erode`。"""
    np = _np()
    if k <= 0:
        return m
    out = m.astype(np.float32)
    for axis in (0, 1):
        pad = [(k, k) if i == axis else (0, 0) for i in range(2)]
        p = np.pad(out, pad, mode="constant", constant_values=0.0)
        acc = np.full_like(out, np.inf)
        for i in range(2 * k + 1):
            sl = [slice(None)] * 2
            sl[axis] = slice(i, i + out.shape[axis])
            acc = np.minimum(acc, p[tuple(sl)])
        out = acc
    return out


def _blur2d(m, k):
    """可分离盒式模糊（两次一维滑动窗口），O(n)。"""
    np = _np()
    if k <= 0:
        return m
    out = m.astype(np.float32)
    for axis in (0, 1):
        pad = [(k, k) if i == axis else (0, 0) for i in range(2)]
        p = np.pad(out, pad, mode="edge")
        acc = np.zeros_like(out)
        for i in range(2 * k + 1):
            sl = [slice(None)] * 2
            sl[axis] = slice(i, i + out.shape[axis])
            acc += p[tuple(sl)]
        out = acc / (2 * k + 1)
    return out


# 人脸修复迭代次数。
#
# ⚠️ 实测（脸区梯度能量，越高越清晰；原始未换脸的基准 14.71）：
#   0 次 7.67 → 1 次 8.93 → 2 次 9.67 → 3 次 10.21
# 数值上一直涨，但**观感上 3 次开始"塑料化"**（脸发亮发灰、五官被磨平）。
# 2 次是清晰度与真实感的甜点：眼睛有神、眉毛牙齿结构完整、皮肤纹理仍在。
# 这个数字是看效果定的，不是算出来的 —— 改之前请重新出图肉眼比对。
GFPGAN_ITERS = 2

# 关键点几何漂移上限（以眼距为单位）。超过就**回退到上一轮**。
#
# # 为什么需要这个守卫
#
# GFPGAN 是在"标准正脸"上训练的。目标脸**侧脸 + 夸张表情**（如 3/4 侧 + 大笑）
# 时，它会强行把五官掰成正面闭嘴上扬 —— 实测每迭代一次偏差累积，嘴角被拉出
# 不自然的沟、整脸发灰，越修越糟（这是模型的训练分布限制，不是参数问题）。
#
# 与其事前猜姿态（换脸后关键点已被归正，猜不准），不如**事后验效果**：
# 迭代后重新检测，比较关键点相对几何（除以眼距归一化，消除尺度影响）。
#
# ⚠️ **专盯嘴角，不看整体平均**。实测拆解第 1 轮的逐点位移：
#     眼 0.005 / 0.011，鼻 0.008，**嘴角 0.039 / 0.033**
#   嘴角是眼睛的 7 倍 —— GFPGAN 正是在"掰嘴"（把大笑改成闭嘴）。
#   用整体均值会被眼睛的小位移稀释掉，抓不住真正的病灶。
GFPGAN_MAX_MOUTH_DRIFT = 0.020


def _kps_geometry(kps):
    """关键点的**尺度无关**几何表示：以质心为原点、眼距为单位。"""
    np = _np()
    k = np.array(kps, dtype=np.float32).reshape(5, 2)
    eye = np.linalg.norm(k[0] - k[1])
    return (k - k.mean(axis=0)) / max(eye, 1e-6)


def _restore_with_guard(img):
    """迭代修复，但用"嘴角几何漂移"守住表情不变形。

    返回修复后的图。若某轮把嘴角掰动过多，**回退到该轮之前**的结果
    （宁可少修一点也不要表情被改写）。
    """
    np = _np()

    faces = _detect_faces(img)
    if not faces:
        return img
    base_geo = _kps_geometry(faces[0][2])

    best = img
    for i in range(GFPGAN_ITERS):
        log("restoring", "正在修复人脸细节（%d/%d）…" % (i + 1, GFPGAN_ITERS))
        cur_faces = _detect_faces(best)
        if not cur_faces:
            break
        candidate = _restore_face(best, cur_faces[0][2], cur_faces[0][0])

        # 校验：修复后脸还在吗？嘴角被掰歪了吗？
        new_faces = _detect_faces(candidate)
        if not new_faces:
            log("restoring", "修复后检测不到人脸，已回退")
            break
        new_geo = _kps_geometry(new_faces[0][2])
        # 角标 3/4 是左右嘴角（见 ARCFACE_DST 的顺序）
        mouth_drift = float(np.linalg.norm(new_geo[3] - base_geo[3]) +
                            np.linalg.norm(new_geo[4] - base_geo[4])) / 2.0
        if mouth_drift > GFPGAN_MAX_MOUTH_DRIFT:
            log("restoring", "修复会改写表情（嘴角漂移 %.4f），已保留上一轮结果" % mouth_drift)
            break
        best = candidate

    return best


def _restore_face(img, kps, bbox, size=512):
    """对已定位的人脸做 GFPGAN 修复，返回修复后的整图。

    # ⚠️ 为什么不能用"关键点相似变换对齐"（踩过的大坑）

    曾用与换脸同一套做法：把脸按 5 点相似变换塞进 **512 正方形**，跑 GFPGAN，
    再反向铺回。结果**脸被纵向拉长、肤色发灰、还出现方形边界**。

    根因：人脸检测框的宽高比约 **0.65**（窄高），相似变换硬把它压进 1.0 的
    正方形 —— GFPGAN 会在正方形的**边缘生成内容**，反向铺回时这些内容被再次
    非等比拉伸，就成了"马脸 + 拼接方框"。
    相似变换自己正反是互逆的，但 GFPGAN **在中途改写了边缘像素**，
    这个改写被拉伸后就露馅了。

    # 正确做法：按 bbox 等比裁出正方形 + 留边

    以人脸中心取**正方形**区域（边长 = bbox 长边 × 1.7），直接 resize 到 512。
    这样 GFPGAN 看到的画面比例与人脸真实比例一致，全程无非等比变形。
    """
    np = _np()
    import onnxruntime as ort

    h, w = img.shape[:2]
    bw, bh = bbox[2] - bbox[0], bbox[3] - bbox[1]
    cx, cy = (bbox[0] + bbox[2]) / 2.0, (bbox[1] + bbox[3]) / 2.0

    # 边长取长边 × 1.7：留出额头/下巴/耳朵，给 GFPGAN 足够上下文。
    # 太小 → 脸贴边容易被拉伸；太大 → 喂进过多头发/背景，模型会脑补假纹理。
    side = max(bw, bh) * 1.7
    half = side / 2.0
    x1, y1 = int(round(cx - half)), int(round(cy - half))
    x2, y2 = int(round(cx + half)), int(round(cy + half))

    # 越界用边缘复制补齐（黑边会让模型误判为"脸的边界"）
    pad_l, pad_t = max(0, -x1), max(0, -y1)
    pad_r, pad_b = max(0, x2 - w), max(0, y2 - h)
    crop = img[max(0, y1):min(h, y2), max(0, x1):min(w, x2)]
    if crop.size == 0:
        return img
    if pad_l or pad_t or pad_r or pad_b:
        crop = np.pad(crop, ((pad_t, pad_b), (pad_l, pad_r), (0, 0)), mode="edge")

    src_h, src_w = crop.shape[:2]
    # ⚠️ 必须正方形 resize（GFPGAN 定尺 512×512）。crop 已按正方形取，
    # 所以这里是**等比**缩放，不引入变形。
    resized = _resize(crop, (size, size))

    sess = ort.InferenceSession(
        os.path.join(models_dir(), "gfpgan_1.4.onnx"), providers=["CPUExecutionProvider"]
    )
    # GFPGAN 吃 BGR、/255 归一化的 NCHW（官方实现同样是 cv2 BGR + /255）
    blob = (resized[:, :, ::-1].astype(np.float32) / 255.0).transpose(2, 0, 1)[None]
    out = sess.run(None, {sess.get_inputs()[0].name: blob})[0]
    restored = out[0].transpose(1, 2, 0)[:, :, ::-1]  # 回 RGB
    restored = np.clip(restored * 255.0, 0, 255).astype(np.uint8)

    # 缩回裁剪尺寸，去掉补边后贴回（正方形 → 无变形）
    back = _resize(restored, (src_w, src_h))
    valid_h = min(h, y2) - max(0, y1)
    valid_w = min(w, x2) - max(0, x1)
    if valid_h <= 0 or valid_w <= 0:
        return img
    valid = back[pad_t:pad_t + valid_h, pad_l:pad_l + valid_w]

    oy1, ox1 = max(0, y1), max(0, x1)
    if valid.shape[0] == 0 or valid.shape[1] == 0:
        return img

    # ⚠️ 用**软掩码**而不是整块硬贴：GFPGAN 修复区的肤色/亮度比原图更均匀，
    # 硬贴会在方形边界留下可见接缝（实测就是"能看到拼接框"）。
    # 椭圆略小于裁剪块 + 大羽化，让过渡落在脖子/背景这些平缓区域。
    out_img = img.astype(np.float32).copy()
    ey, ex = np.mgrid[0:valid.shape[0], 0:valid.shape[1]]
    mcx, mcy = valid.shape[1] / 2.0, valid.shape[0] / 2.0
    dist = ((ex - mcx) / (valid.shape[1] * 0.44)) ** 2 + \
           ((ey - mcy) / (valid.shape[0] * 0.46)) ** 2
    mask = np.zeros((valid.shape[0], valid.shape[1]), np.float32)
    mask[dist <= 1] = 1.0
    mask = _blur2d(mask, max(int(valid.shape[1] * 0.06), 8))[:, :, None]

    region = out_img[oy1:oy1 + valid.shape[0], ox1:ox1 + valid.shape[1]]
    out_img[oy1:oy1 + valid.shape[0], ox1:ox1 + valid.shape[1]] = \
        region * (1 - mask) + valid.astype(np.float32) * mask
    return np.clip(out_img, 0, 255).astype(np.uint8)


def _apply_emap(emb):
    """把 ArcFace 身份特征映射成 inswapper 需要的潜码。

    # 为什么必须做这一步

    `inswapper_128.onnx` 里有一个 512×512 的初始化器（`buff2fs`），
    在 ONNX 图中**被标记为未使用**（onnxruntime 会打印 "Removing initializer
    'buff2fs'" 警告）。但官方 `inswapper.py` 明确会 `np.dot(latent, emap)`——
    这是"识别特征 → 换脸潜码"的线性映射，**语义上不可省**。
    直接拿 ArcFace 特征喂进去，换出来的人会不像源脸。

    # 为什么缓存在模块级变量而不是 session 上

    读 emap 要把 554MB 的 onnx 文件完整解析一遍（`onnx.load`）。挂在 session
    对象上看似省事，但 session 是每次调用新建的 → 缓存永不命中，每次换脸
    都要多花几秒解析。模块级变量跨调用复用才是真正省这一次开销。
    """
    np = _np()
    global _EMAP_CACHE
    if _EMAP_CACHE is None:
        import onnx
        from onnx import numpy_helper

        model = onnx.load(os.path.join(models_dir(), "inswapper_128.onnx"))
        # 约定：emap 是最后一个初始化器（官方实现也这么取）
        _EMAP_CACHE = numpy_helper.to_array(model.graph.initializer[-1]).astype(np.float32)
    latent = emb.reshape(1, -1).astype(np.float32) @ _EMAP_CACHE
    norm = np.linalg.norm(latent)
    return (latent / max(norm, 1e-6)).astype(np.float32)


def _run_swapper(aligned, src_emb, model_key):
    """按模型跑换脸网络，返回 128/256 的 RGB uint8 脸。

    # 为什么不能共用一条预处理链（每个模型一个坑，全部实测核对过 facefusion 源码）

    | 模型 | 对齐模板 | 输入归一化 | source 特征 | 输出还原 |
    |---|---|---|---|---|
    | inswapper_128 | arcface（ARCFACE_DST，112 基准像素值） | /255 | **过 emap**（模型内 `buff2fs`） | clip(0,1)*255 |
    | hyperswap_256 | **arcface_128**（归一化模板，与 112_v2 数值不同！） | (x/255-0.5)/0.5 | **normed 特征直入**（不过 emap！） | x*0.5+0.5 → clip → *255 |

    两个最阴的坑：
    - **hyperswap 吃 L2 归一化后的原始 ArcFace 特征**。照搬 inswapper 的 emap
      处理会把特征映射到错误的潜空间，换出来完全不像源脸（还不报错）。
    - hyperswap 是 **fp16 导出**，输出仍是 0..1 float32；输入名是 `target`/`source`
      与 inswapper 相同（实测核对过 graph IO）。
    """
    np = _np()
    import onnxruntime as ort

    path = os.path.join(models_dir(), MODELS[model_key]["single"])
    sess = ort.InferenceSession(path, providers=["CPUExecutionProvider"])

    if model_key == "swapper":
        # inswapper：/255 直入；特征过 emap（模型内最后一个初始化器）
        blob_t = (aligned.astype(np.float32) / 255.0).transpose(2, 0, 1)[None]
        latent = _apply_emap(src_emb)
        out = sess.run(None, {"target": blob_t, "source": latent})[0]
        return np.clip(out[0].transpose(1, 2, 0) * 255.0, 0, 255).astype(np.uint8)

    # hyperswap：官方 mean=std=0.5 → (x/255 - 0.5)/0.5 = x/127.5 - 1。
    # ⚠️ 只做 /255 是实测踩过的坑：输入分布整体偏移，输出画面发灰、相似度虚低。
    blob_t = (aligned.astype(np.float32) / 127.5 - 1.0).transpose(2, 0, 1)[None]
    # 特征：normed 直入（w600k_r50 出来的本来就是 L2 归一化的，不过 emap）
    latent = src_emb.reshape(1, -1).astype(np.float32)
    norm = np.linalg.norm(latent)
    latent = (latent / max(norm, 1e-6)).astype(np.float32)
    out = sess.run(None, {"target": blob_t, "source": latent})[0]
    # 输出还原：x*0.5+0.5 → clip → *255（官方 normalize_crop_frame 同序）
    o = out[0].transpose(1, 2, 0) * 0.5 + 0.5
    return np.clip(o * 255.0, 0, 255).astype(np.uint8)


def run_swap(target_path, source_path, output_path, restore=False, model="inswapper"):
    """把 source 图里的人脸换到 target 图的人脸上。

    # restore 为什么默认关（2026-10-09 两轮实测的结论）

    GFPGAN 修复对换脸结果是**负优化**：它按自己的人脸先验重生成整张脸，
    皮肤塑料化、发际线改写、肤色发灰 —— 换脸本身肤色/结构都对（实测
    脸区 RGB [184,143,120] vs 原图 [183,141,117]），糊一点也比蜡像强。
    几何守卫只能拦"五官被掰歪"，拦不住"质感被毁"。所以改为显式开关，
    由用户自己权衡。

    # 为什么是两个文件而不是"当前画布 + 一张源脸"

    源脸必须是一张**独立的清晰正脸照**（用户通常没有把它放进画布）。
    目标则是编辑器里的当前画面。所以这个接口天然是"源文件 + 目标 base64"。
    """
    np = _np()
    import onnxruntime as ort
    from PIL import Image

    for f in ["det_10g.onnx", "w600k_r50.onnx", "inswapper_128.onnx"]:
        if not os.path.isfile(os.path.join(models_dir(), f)):
            raise RuntimeError("换脸模型未就绪，请先下载")

    target = np.array(Image.open(target_path).convert("RGB"))
    source = np.array(Image.open(source_path).convert("RGB"))

    log("detecting", "正在检测源人脸…")
    src_emb, _, _, src_score = _detect_and_embed(source, "源图")

    log("detecting", "正在检测目标人脸…")
    # 目标脸只需要**位置**（bbox/kps），不需要身份特征 —— 换脸是把源脸
    # 的特征写进目标脸的姿态里，目标脸自己的特征用不上。所以走
    # `_detect_faces` 而不是 `_detect_and_embed`，省一次 ArcFace 推理。
    tgt_faces = _detect_faces(target)
    if not tgt_faces:
        raise RuntimeError("目标图没有检测到人脸 —— 请换一张正脸清晰、光线充足的照片")
    _, tgt_score, tgt_kps = tgt_faces[0]

    log("swapping", "正在换脸…")
    # 模型选择：inswapper（默认，快） / hyperswap（256 原生，更清晰）。
    # ⚠️ 对齐画布尺寸由模型决定：hyperswap 输入是 256×256，喂 128 直接
    # INVALID_ARGUMENT。模板同为 arcface（比例一致），只是画布放大。
    swap_size = {"inswapper": SWAP_SIZE, "hyperswap": 256, "hyperswap_1a": 256}[model]
    # hyperswap 官方对齐模板是 arcface_128（归一化坐标），与 inswapper 的
    # arcface_112_v2 数值不同（眼睛 y 差 10%），必须分模板对齐。
    template = "arcface_128" if model != "inswapper" else "arcface"
    aligned = _align_face(target, tgt_kps, swap_size, template)
    model_key = {
        "inswapper": "swapper",
        "hyperswap": "swapper_hyperswap",
        "hyperswap_1a": "swapper_hyperswap_1a",
    }.get(model)
    if model_key is None:
        raise RuntimeError("未知换脸模型：%s（可选 inswapper / hyperswap）" % model)
    if not os.path.isfile(os.path.join(models_dir(), MODELS[model_key]["single"])):
        raise RuntimeError("%s 模型未就绪，请先下载（%s）" % (
            MODELS[model_key]["label"], MODELS[model_key]["single"]))
    swapped = _run_swapper(aligned, src_emb, model_key)

    log("blending", "正在融合回原图…")
    result = _paste_back(swapped, tgt_kps, target, swap_size, template)

    # 修复是**显式可选**（见 run_swap 的 docstring）：默认纯换脸。
    # 模型缺失时静默跳过 —— 不该因为可选增强没下就整体失败。
    if restore:
        if os.path.isfile(os.path.join(models_dir(), "gfpgan_1.4.onnx")):
            result = _restore_with_guard(result)
        else:
            log("restoring", "未下载修复模型，跳过细节修复")

    Image.fromarray(result).save(output_path, "PNG")
    log("done", "换脸完成（源脸置信度 %.2f，目标 %.2f）" % (src_score, tgt_score))


# ==================== status ====================

def cmd_status():
    """报告各模型状态（不联网，纯查文件）。"""
    import json
    d = models_dir()
    out = {"modelsDir": d, "models": {}}
    for name, spec in MODELS.items():
        ready = model_ready(name)
        size = 0
        if ready:
            for f in spec["files"]:
                p = os.path.join(d, f)
                if os.path.isfile(p):
                    size += os.path.getsize(p)
        out["models"][name] = {
            "label": spec["label"],
            "ready": ready,
            "sizeMb": round(size / 1048576, 1),
            "downloadMb": spec["size_mb"],
        }
    # 解释器可用性也一并报告，前端好一次性给引导
    try:
        import onnxruntime  # noqa: F401
        out["runtime"] = True
    except ImportError:
        out["runtime"] = False
    print(json.dumps(out, ensure_ascii=False))


# ==================== CLI ====================

def main():
    ap = argparse.ArgumentParser(description="SuperTool AI 图像推理")
    sub = ap.add_subparsers(dest="cmd", required=True)

    sub.add_parser("status")

    p_dl = sub.add_parser("download")
    # "face*" 是模型组：face=inswapper / face-hyperswap / face-hyperswap_1a
    p_dl.add_argument("model",
                      choices=list(MODELS.keys()) + ["face", "face-hyperswap", "face-hyperswap_1a"])

    p_sam = sub.add_parser("sam")
    p_sam.add_argument("image")
    p_sam.add_argument("output")
    # x,y,label —— 比例坐标。label: 1 正样本 / 0 负样本
    p_sam.add_argument("--point", action="append", default=[], metavar="X,Y,LABEL")

    p_in = sub.add_parser("inpaint")
    p_in.add_argument("image")
    p_in.add_argument("mask")
    p_in.add_argument("output")
    p_in.add_argument("--expand", type=float, default=0.0,
                      help="扩图比例（0.2 = 四周各扩 20%%）")

    p_swap = sub.add_parser("swap")
    p_swap.add_argument("target")   # 被换脸的目标图（编辑器当前画面）
    p_swap.add_argument("source")   # 提供人脸的身份图
    p_swap.add_argument("output")
    p_swap.add_argument("--restore", action="store_true",
                        help="换脸后做人脸细节修复（默认关：GFPGAN 会蜡像化）")
    p_swap.add_argument("--model", default="inswapper",
                        choices=["inswapper", "hyperswap", "hyperswap_1a"],
                        help="换脸模型：inswapper=128 基线（快）/ hyperswap=256 原生（更清晰）")

    args = ap.parse_args()

    try:
        if args.cmd == "status":
            cmd_status()
        elif args.cmd == "download":
            download_model(args.model)
        elif args.cmd == "sam":
            points = []
            for raw in args.point:
                parts = raw.split(",")
                if len(parts) != 3:
                    raise RuntimeError("提示点格式应为 x,y,label：%s" % raw)
                points.append((float(parts[0]), float(parts[1]), int(parts[2])))
            run_sam(args.image, args.output, points)
        elif args.cmd == "inpaint":
            run_inpaint(args.image, args.mask, args.output, expand=args.expand)
        elif args.cmd == "swap":
            run_swap(args.target, args.source, args.output, restore=args.restore, model=args.model)
    except Exception as e:  # noqa: BLE001 —— 顶层兜底：把异常变成可读的一行
        log("error", "%s: %s" % (type(e).__name__, e))
        sys.exit(1)


if __name__ == "__main__":
    main()