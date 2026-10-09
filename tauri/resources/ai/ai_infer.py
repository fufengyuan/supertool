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
FACE_MODELS = ["det", "rec", "swapper", "gfpgan"]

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
    if name == "face":
        # 换脸要三个模型协同，一次全下（前面的先下完，用户能尽早看到进展）
        for m in FACE_MODELS:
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


def _align_face(img, landmarks, size):
    """按 5 个关键点把人脸对齐成 size×size（相似变换：旋转+等比缩放+平移）。

    # 为什么用相似变换而不是仿射

    仿射允许"拉伸"（x/y 方向不等比），会把人脸压扁或拉长。人脸姿态差异
    主要是旋转和尺度，用相似变换（4 自由度）足够，且**不会引入形变**。
    这也正是 ArcFace 官方的做法。
    """
    np = _np()
    from skimage import transform as trans

    if size == ARC_SIZE:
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


def _paste_back(swapped, kps, target_img, size):
    """把换好的 128×128 脸贴回原图对应位置。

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
    ratio = size / float(ARC_SIZE)
    dst = np.array(ARCFACE_DST, dtype=np.float32) * ratio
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


def _restore_face(img, kps, bbox, size=512):
    """对已定位的人脸做 GFPGAN 修复，返回修复后的整图。

    # 为什么用"关键点对齐"而不是"bbox 外扩裁剪"

    初版用 `bbox 长边 × 2` 的正方形裁剪，实测**上边界超出检测框 175px** ——
    把大片额头和头发也喂给了 GFPGAN。而 GFPGAN 对"像人脸但缺细节"的区域会
    **强行生成纹理**（这是它的已知特性），结果头顶出现一层不自然的假纹理。

    改用与换脸同一套做法：**按 5 个关键点相似变换对齐到 512**。
    这样人脸在框内占比稳定（~85%），额头/头发占比小，模型不会乱脑补。

    # 掩码为什么可以用羽化的正向逆变换

    修复是"增强"而非"替换"，边界只需羽化过渡，不必精确贴边。
    用与对齐互逆的变换把修复结果铺回原图，再叠一个软掩码即可。
    """
    np = _np()
    import onnxruntime as ort
    from skimage import transform as trans

    h, w = img.shape[:2]

    # 按关键点对齐到 512（与 `_align_face` 同源，只是目标尺寸不同）
    src = np.array(kps, dtype=np.float32).reshape(5, 2)
    dst = np.array(ARCFACE_DST, dtype=np.float32) * (size / float(ARC_SIZE))
    tform = _similarity(src, dst)
    # 对齐图：输出 = 512 空间 → 用 inverse（见 `_align_face` 的方向说明）
    aligned = trans.warp(img, tform.inverse, output_shape=(size, size),
                         preserve_range=True).astype(np.uint8)

    sess = ort.InferenceSession(
        os.path.join(models_dir(), "gfpgan_1.4.onnx"), providers=["CPUExecutionProvider"]
    )
    # GFPGAN 吃 BGR、/255 归一化的 NCHW（官方实现同样是 cv2 BGR + /255）
    blob = (aligned[:, :, ::-1].astype(np.float32) / 255.0).transpose(2, 0, 1)[None]
    out = sess.run(None, {sess.get_inputs()[0].name: blob})[0]
    restored = out[0].transpose(1, 2, 0)[:, :, ::-1]  # 回 RGB
    restored = np.clip(restored * 255.0, 0, 255).astype(np.uint8)

    # 铺回原图：输出 = 原图空间 → 用正向变换（见 `_paste_back` 的方向说明）
    warped = trans.warp(restored, tform, output_shape=(h, w), preserve_range=True).astype(np.float32)

    # 软掩码：512 空间取人脸椭圆（含下巴），羽化后铺回。
    #
    # ⚠️ 羽化半径要**足够大**：GFPGAN 修复区的肤色/亮度比原图更平滑，
    # 边界处若过渡太窄会留下一道可见的横向接缝（实测在下巴/脖子处最明显）。
    # 用 `size*0.06`（512 → 30px）时过渡带约 49k px，接缝才消失。
    # 掩码同时略外扩到 0.48/0.54，让边界落在脖子/背景这些更平缓的区域。
    mask_small = np.zeros((size, size), np.float32)
    yy, xx = np.mgrid[0:size, 0:size]
    dist = ((xx - size / 2) / (size * 0.48)) ** 2 + ((yy - size / 2) / (size * 0.54)) ** 2
    mask_small[dist <= 1] = 1.0
    mask_full = trans.warp(mask_small, tform, output_shape=(h, w), preserve_range=True)
    mask_full = _blur2d(mask_full, max(int(size * 0.06), 8))[:, :, None]

    out_img = img.astype(np.float32) * (1 - mask_full) + warped * mask_full
    return np.clip(out_img, 0, 255).astype(np.uint8)


# 人脸修复迭代次数。
#
# ⚠️ 实测（脸区梯度能量，越高越清晰；原始未换脸的基准 14.71）：
#   0 次 7.67 → 1 次 8.93 → 2 次 9.67 → 3 次 10.21
# 数值上一直涨，但**观感上 3 次开始"塑料化"**（脸发亮发灰、五官被磨平）。
# 2 次是清晰度与真实感的甜点：眼睛有神、眉毛牙齿结构完整、皮肤纹理仍在。
# 这个数字是看效果定的，不是算出来的 —— 改之前请重新出图肉眼比对。
GFPGAN_ITERS = 2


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


def run_swap(target_path, source_path, output_path):
    """把 source 图里的人脸换到 target 图的人脸上。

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
    aligned = _align_face(target, tgt_kps, SWAP_SIZE)
    sess = ort.InferenceSession(
        os.path.join(models_dir(), "inswapper_128.onnx"), providers=["CPUExecutionProvider"]
    )
    # 预处理严格照抄官方 `inswapper.py`：
    #   ① target 归一化是 **/255**（官方 input_mean=0.0, input_std=255.0），
    #      **不是** ArcFace 那套 (x-127.5)/128。用错会让输出整片死黑
    #      （实测 mean 0.073 vs 正确 0.549）。
    #   ② source 特征要先乘 **emap**（模型内最后一个初始化器，512×512）再 L2 归一化。
    #      emap 是"身份特征 → 换脸潜码"的映射，**不在 ONNX 图内**（图里标为未使用），
    #      必须由调用方施加。漏掉它换出来的人不像源脸。
    #   ③ 输入是 RGB（官方 cv2 BGR + swapRB=True 等价于 RGB 直入）。
    blob_t = (aligned.astype(np.float32) / 255.0).transpose(2, 0, 1)[None]
    latent = _apply_emap(src_emb)
    out = sess.run(None, {"target": blob_t, "source": latent})[0]
    # 输出是 0..1，乘 255 即得 RGB（官方在 BGR 空间做 ::-1，我们全程 RGB 故不翻）
    swapped = np.clip(out[0].transpose(1, 2, 0) * 255.0, 0, 255).astype(np.uint8)

    log("blending", "正在融合回原图…")
    result = _paste_back(swapped, tgt_kps, target, SWAP_SIZE)

    # 换脸后修复：inswapper 输出是 128px 的低频结果，不做这一步就是一张糊脸。
    # 修复模型缺失时**静默跳过**而不是报错 —— 换脸本身已完成，不该因为
    # 一个可选增强没下就整体失败（用户可以先拿到糊脸，再单独下修复模型）。
    if os.path.isfile(os.path.join(models_dir(), "gfpgan_1.4.onnx")):
        # 迭代多次：单次修复收敛不足（实测只挽回一小部分清晰度），
        # 但也不能贪多——过头会塑料化。见 `GFPGAN_ITERS` 的说明。
        for i in range(GFPGAN_ITERS):
            log("restoring", "正在修复人脸细节（%d/%d）…" % (i + 1, GFPGAN_ITERS))
            # 每轮重新检测：修复后的脸位置可能有微调，用新关键点对齐更准
            rfaces = _detect_faces(result)
            if not rfaces:
                break
            result = _restore_face(result, rfaces[0][2], rfaces[0][0])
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
    # "face" 是模型组（一次下齐换脸所需的三个模型）
    p_dl.add_argument("model", choices=list(MODELS.keys()) + ["face"])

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
            run_swap(args.target, args.source, args.output)
    except Exception as e:  # noqa: BLE001 —— 顶层兜底：把异常变成可读的一行
        log("error", "%s: %s" % (type(e).__name__, e))
        sys.exit(1)


if __name__ == "__main__":
    main()