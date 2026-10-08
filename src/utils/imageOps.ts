/**
 * 图像编辑的**纯函数**层：几何计算与画布绘制。
 *
 * # 为什么单独抽出来
 *
 * 这些逻辑（旋转后的尺寸、背景图的填充矩形、渐变的端点）都是**可精确验证的数学**，
 * 但一旦混进组件里就只剩"肉眼看效果对不对"这一种验证手段。抽成纯函数后可以直接
 * 断言数值 —— 填充模式算错会让背景图偏出画布，那种 bug 肉眼很难发现。
 *
 * 本文件**不依赖任何框架**，输入输出都是普通对象/数字。
 */

/** 资源 id：图层只引用 id，不持有像素数据。 */
export type AssetId = string

/** 可供绘制的资源（图片元素或位图）。 */
export interface ImageAsset {
  id: AssetId
  source: CanvasImageSource
  width: number
  height: number
}

/** 按 id 取资源（取不到返回 undefined）。 */
export type AssetResolver = (id: AssetId | null) => ImageAsset | undefined

// ==================== 几何变换 ====================

/**
 * 旋转角度。
 *
 * **只支持 90 的倍数**：任意角度旋转需要重采样并放大画布（角落会留空），
 * 那是"自由旋转"功能该处理的事，与这里的"快速旋转"语义不同。
 */
export type RotateAngle = 0 | 90 | 180 | 270

/** 几何变换。 */
export interface ImageTransform {
  rotate: RotateAngle
  /** 水平翻转（镜像）。 */
  flipH: boolean
  /** 垂直翻转。 */
  flipV: boolean
}

export const IDENTITY_TRANSFORM: ImageTransform = {
  rotate: 0,
  flipH: false,
  flipV: false,
}

/**
 * 变换后的输出尺寸。
 *
 * 旋转 90/270 时宽高**互换** —— 这是画布尺寸与坐标换算的基准，
 * 算错会导致背景图被裁掉一半或四周留白。
 */
export function outputSizeFor(
  w: number,
  h: number,
  t: ImageTransform,
): { w: number; h: number } {
  const swapped = t.rotate === 90 || t.rotate === 270
  return swapped ? { w: h, h: w } : { w, h }
}

// ==================== 背景 ====================

/** 背景类型。 */
export type BackgroundKind = 'transparent' | 'color' | 'gradient' | 'image'

/** 背景图的填充方式（与 CSS object-fit 语义一致）。 */
export type BgFit = 'cover' | 'contain' | 'stretch'

/** 背景配置。 */
export interface BackgroundConfig {
  kind: BackgroundKind
  /** 纯色（CSS 颜色串，支持 #rrggbb / rgba()）。 */
  color: string
  /** 渐变起点色。 */
  gradientFrom: string
  /** 渐变终点色。 */
  gradientTo: string
  /**
   * 渐变角度（度）。**采用 CSS `linear-gradient` 的约定**：
   * `0` = 从下到上，`90` = 从左到右，`180` = 从上到下（顺时针增长）。
   *
   * ⚠️ 必须与 CSS 一致：侧栏的渐变预览色块用的是 CSS `linear-gradient(Ndeg, …)`，
   * 而画布用自己的绘制函数。两者约定不同的话，**预览会骗人**
   * （用户看到预览是横向渐变，导出来却是纵向）。
   */
  gradientAngle: number
  /** 背景图资源 id。 */
  imageAssetId: AssetId | null
  /** 背景图填充方式。 */
  imageFit: BgFit
}

export const DEFAULT_BACKGROUND: BackgroundConfig = {
  kind: 'transparent',
  color: '#ffffff',
  gradientFrom: '#ffffff',
  gradientTo: '#c7d2fe',
  // 90° = 从左到右（CSS 约定），最常用的渐变方向
  gradientAngle: 90,
  imageAssetId: null,
  imageFit: 'cover',
}

/** 一个矩形。 */
export interface Rect {
  x: number
  y: number
  w: number
  h: number
}

/**
 * 计算**源图**在目标区域内的绘制矩形（居中）。
 *
 * - `cover`：铺满目标，超出部分被裁 —— 短边对齐，用于背景图
 * - `contain`：完整可见，可能留边 —— 长边对齐
 * - `stretch`：拉伸铺满，不保持比例
 *
 * 退化输入（源或目标尺寸为 0/负）一律返回目标矩形，避免出现 NaN 坐标
 * —— NaN 传给 drawImage 会**静默不画**，排查起来非常费劲。
 */
export function fitRect(
  srcW: number,
  srcH: number,
  dstW: number,
  dstH: number,
  mode: BgFit,
): Rect {
  if (mode === 'stretch' || srcW <= 0 || srcH <= 0 || dstW <= 0 || dstH <= 0) {
    return { x: 0, y: 0, w: dstW, h: dstH }
  }
  const scale =
    mode === 'cover'
      ? Math.max(dstW / srcW, dstH / srcH)
      : Math.min(dstW / srcW, dstH / srcH)
  const w = srcW * scale
  const h = srcH * scale
  return { x: (dstW - w) / 2, y: (dstH - h) / 2, w, h }
}

/**
 * 由角度算出线性渐变的两端点（相对画布中心）。
 *
 * # 角度约定（与 CSS `linear-gradient` 完全一致）
 *
 * CSS 的角度是「渐变线指向的方向」，0° 指向上方，顺时针增长：
 * - `0°` → 从下到上
 * - `90°` → 从左到右
 * - `180°` → 从上到下
 *
 * 换算到画布坐标（y 轴向下）：`dx = sin θ`，`dy = -cos θ`。
 * 这个映射必须精确 —— 侧栏预览用 CSS 渲染、画布用本函数渲染，
 * 两者不一致会让预览与导出结果不符。
 *
 * # 为什么取投影长度而非固定半径
 *
 * 固定半径会让窄长画布上的渐变在中途就结束（看起来像纯色块）。
 * 投影长度 `|w·cos| + |h·sin|` 能保证渐变恰好铺满整个画布。
 */
export function gradientEndpoints(
  w: number,
  h: number,
  angleDeg: number,
): { x0: number; y0: number; x1: number; y1: number } {
  const rad = (angleDeg * Math.PI) / 180
  const dx = Math.sin(rad)
  const dy = -Math.cos(rad)
  // 沿该方向把画布投影到轴线上的总长度
  const len = Math.abs(w * dx) + Math.abs(h * dy)
  const cx = w / 2
  const cy = h / 2
  const half = len / 2
  return {
    x0: cx - dx * half,
    y0: cy - dy * half,
    x1: cx + dx * half,
    y1: cy + dy * half,
  }
}

/**
 * 绘制背景。
 *
 * 调用方需保证 `w`/`h` 与画布尺寸一致；本函数**不清空画布**（透明背景时
 * 需要保留已有内容），清空由调用方负责。
 */
export function drawBackground(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  bg: BackgroundConfig,
  resolve: AssetResolver,
): void {
  if (w <= 0 || h <= 0) {
    return
  }

  switch (bg.kind) {
    case 'transparent':
      // 什么都不画 = 保留透明（PNG 导出时即透明背景）
      return

    case 'color':
      ctx.fillStyle = bg.color
      ctx.fillRect(0, 0, w, h)
      return

    case 'gradient': {
      const p = gradientEndpoints(w, h, bg.gradientAngle)
      const g = ctx.createLinearGradient(p.x0, p.y0, p.x1, p.y1)
      g.addColorStop(0, bg.gradientFrom)
      g.addColorStop(1, bg.gradientTo)
      ctx.fillStyle = g
      ctx.fillRect(0, 0, w, h)
      return
    }

    case 'image': {
      const asset = resolve(bg.imageAssetId)
      if (!asset) {
        // 背景图缺失（如资源被释放）时**明确什么都不画**，而不是画成黑色 ——
        // 用户看到"背景没了"会去检查设置，看到"背景变黑"则会怀疑图片坏了
        return
      }
      const r = fitRect(asset.width, asset.height, w, h, bg.imageFit)
      ctx.drawImage(asset.source, r.x, r.y, r.w, r.h)
      return
    }
  }
}

// ==================== 主体绘制 ====================

/**
 * 按变换绘制主体图（居中 + 旋转 + 翻转）。
 *
 * 顺序很关键：**先平移到中心，再旋转，再翻转，最后以中心为原点画图**。
 * 若先画图再旋转（以左上角为原点），图会绕画布左上角转出可视区。
 */
export function drawTransformed(
  ctx: CanvasRenderingContext2D,
  asset: ImageAsset,
  outW: number,
  outH: number,
  t: ImageTransform,
): void {
  if (outW <= 0 || outH <= 0 || asset.width <= 0 || asset.height <= 0) {
    return
  }
  ctx.save()
  ctx.translate(outW / 2, outH / 2)
  if (t.rotate !== 0) {
    ctx.rotate((t.rotate * Math.PI) / 180)
  }
  if (t.flipH || t.flipV) {
    ctx.scale(t.flipH ? -1 : 1, t.flipV ? -1 : 1)
  }
  ctx.drawImage(asset.source, -asset.width / 2, -asset.height / 2)
  ctx.restore()
}

/**
 * 计算预览渲染尺寸。
 *
 * # 为什么要限制
 *
 * 交互式调参（拖滑块）时若按原图全分辨率重绘，一张 4000×3000 的图每帧要处理
 * 1200 万像素，拖动手感会明显发涩。预览降到上限内即可 —— **导出时仍用全分辨率**，
 * 所以画质不受影响。
 */
export function previewSize(
  w: number,
  h: number,
  maxSide = 1600,
): { w: number; h: number; scale: number } {
  if (w <= 0 || h <= 0) {
    return { w: 0, h: 0, scale: 1 }
  }
  const longest = Math.max(w, h)
  const scale = longest > maxSide ? maxSide / longest : 1
  return {
    w: Math.max(1, Math.round(w * scale)),
    h: Math.max(1, Math.round(h * scale)),
    scale,
  }
}