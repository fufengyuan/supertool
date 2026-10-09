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
}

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
    """下载并解压模型。已存在则直接返回（幂等）。

    # 为什么用 huggingface_hub 而不是自己 urllib

    **实测**：裸 urllib 在这台机器上 `urlopen` 直接超时（镜像首次连接慢），
    而 venv 里已装的 `huggingface_hub` 自带重试、断点续传、镜像适配 ——
    实测同一网络下 208MB 稳定下完（1 分钟）。**别重造轮子**。

    它把文件放进 HF 缓存（`~/.cache/huggingface`），我们再**拷贝**到模型目录：
    直接 symlink 会在用户清理缓存后变成死链，拷贝更稳（模型总共才 200MB）。
    """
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
    p_dl.add_argument("model", choices=list(MODELS.keys()))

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
    except Exception as e:  # noqa: BLE001 —— 顶层兜底：把异常变成可读的一行
        log("error", "%s: %s" % (type(e).__name__, e))
        sys.exit(1)


if __name__ == "__main__":
    main()