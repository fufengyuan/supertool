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

// ==================== 滤镜 ====================

/**
 * 滤镜参数。
 *
 * # 为什么用"归一化倍率"而不是绝对像素值
 *
 * 亮度/对比度/饱和度这些若用 `-100..100` 的绝对刻度，**非专业用户很难预判**
 * 拖到 30 是什么效果。这里统一用 `0..2` 的倍率（`1` = 不变），语义更直接：
 * `1.2` 就是"多两成"。零值即中性，无需记"中点是 50"。
 *
 * # 为什么不用 canvas `ctx.filter`（CSS filter）
 *
 * 它看似省事，但有两个硬伤：
 * 1. **各引擎实现不一致**（Safari 与 Chrome 对饱和度的算法不同），
 *    同一组参数在不同平台导出不同结果；
 * 2. **不与导出流程对齐**：`ctx.filter` 只作用于绘制，取不到数值，导致
 *    "所见即所得"依赖浏览器实现细节。
 *
 * 自己按像素算虽然慢一点，但**结果确定、可测试**。
 */
export interface FilterConfig {
  /** 亮度倍率（0 = 全黑，1 = 不变，2 = 加亮一倍）。 */
  brightness: number
  /** 对比度倍率（0 = 全灰，1 = 不变）。 */
  contrast: number
  /** 饱和度倍率（0 = 灰度，1 = 不变，2 = 浓艳）。 */
  saturation: number
  /** 色温：负值偏冷（蓝），正值偏暖（橙）。范围 -1..1。 */
  temperature: number
  /** 锐化强度（0 = 不变，最大 1）。 */
  sharpen: number
  /** 复古/褪色（0 = 不变，最大 1）。 */
  fade: number
}

/** 滤镜的中性值（不做任何改变）。 */
export const NEUTRAL_FILTER: FilterConfig = {
  brightness: 1,
  contrast: 1,
  saturation: 1,
  temperature: 0,
  sharpen: 0,
  fade: 0,
}

/** 判断滤镜是否为中性（无任何改变）。 */
export function isNeutralFilter(f: FilterConfig): boolean {
  return (
    f.brightness === 1 &&
    f.contrast === 1 &&
    f.saturation === 1 &&
    f.temperature === 0 &&
    f.sharpen === 0 &&
    f.fade === 0
  )
}

/**
 * 色温偏移量（加到 R/B 通道上的值）。
 *
 * 暖（正）加红减蓝，冷（负）反之。系数 40 是经验值：再大就明显偏色到失真，
 * 再小则滑块拖到底也看不出区别。
 */
export function temperatureShift(temp: number): { r: number; b: number } {
  const t = Math.max(-1, Math.min(1, temp))
  return { r: t * 40, b: -t * 40 }
}

/**
 * 对像素数据应用颜色类滤镜（亮度/对比度/饱和度/色温/褪色）。
 *
 * **就地修改** `data`（Uint8ClampedArray）—— 图像动辄上千万像素，
 * 再复制一份会让内存翻倍，这里不值得为函数纯度付这个代价。
 *
 * 按通道独立计算，顺序固定为：
 * `亮度 → 对比度 → 饱和度 → 色温 → 褪色`
 * 顺序会影响结果，改动时需同步更新测试中的期望值。
 *
 * `Uint8ClampedArray` 会自动把结果截断到 0..255（含 NaN → 0），
 * 所以无需手动 clamp。
 */
export function applyColorFilters(data: Uint8ClampedArray, f: FilterConfig): void {
  const { r: tempR, b: tempB } = temperatureShift(f.temperature)
  const brightness = f.brightness
  const contrast = f.contrast
  const sat = f.saturation
  const fade = Math.max(0, Math.min(1, f.fade))

  // 灰度权重用 Rec.709（与 sRGB 的亮度感知一致；Rec.601 在红色上偏差明显）
  const LR = 0.2126
  const LG = 0.7152
  const LB = 0.0722

  for (let i = 0; i < data.length; i += 4) {
    let r = data[i]
    let g = data[i + 1]
    let b = data[i + 2]

    // 1) 亮度：乘法而非加法 —— 加常数会让暗部先饱和，整体发灰
    if (brightness !== 1) {
      r *= brightness
      g *= brightness
      b *= brightness
    }

    // 2) 对比度：围绕中灰 128 拉伸
    if (contrast !== 1) {
      r = (r - 128) * contrast + 128
      g = (g - 128) * contrast + 128
      b = (b - 128) * contrast + 128
    }

    // 3) 饱和度：向灰度插值（sat=0 完全灰度，sat=1 不变）
    if (sat !== 1) {
      const lum = LR * r + LG * g + LB * b
      r = lum + (r - lum) * sat
      g = lum + (g - lum) * sat
      b = lum + (b - lum) * sat
    }

    // 4) 色温
    if (tempR !== 0) {
      r += tempR
      b += tempB
    }

    // 5) 褪色：抬黑场 + 压低对比，做出"老照片"的朦胧感。
    //    只做乘法（把颜色推向中间灰）而不是简单加偏移，
    //    否则会整体泛白且暗部糊成一片。
    if (fade > 0) {
      const k = 1 - fade * 0.35
      r = r * k + 128 * (1 - k)
      g = g * k + 128 * (1 - k)
      b = b * k + 128 * (1 - k)
    }

    data[i] = r
    data[i + 1] = g
    data[i + 2] = b
    // alpha 不动
  }
}

/**
 * HSL 精细调色配置。
 *
 * # 为什么与 `FilterConfig` 分开
 *
 * `FilterConfig` 是「整体调色」，参数用倍率（`1` = 不变），适合快速套预设；
 * HSL 是「按色相通道精准改」，需要**色相选择 + 色相范围内的局部作用**，
 * 两者的交互与语义都不同（HSL 不会整体改亮度，只动选中的色）。
 *
 * # 为什么用「色相中心 ± 带宽」
 *
 * 直接给 6 个固定通道（红/黄/绿/青/蓝/品红）不够灵活 —— 用户想调"橙色"时
 * 只能二选一将就。这里用**色相中心 + 作用带宽 + 羽化**，滑块可以停在任意色相上，
 * 且羽化让边界过渡自然（硬切会在调整量大时出现色带）。
 */
export interface HslConfig {
  /** 是否启用。 */
  enabled: boolean
  /** 目标色相中心（0..360，0=红、120=绿、240=蓝）。 */
  hue: number
  /** 作用带宽（度，1..180）。色相落在中心 ± 带宽内才被影响。 */
  range: number
  /** 边缘羽化（0..1）。0 = 硬边界，1 = 从中心向外线性衰减。 */
  feather: number
  /** 色相偏移（-180..180 度）。 */
  hueShift: number
  /** 饱和度倍率（0..2，1 = 不变）。 */
  saturation: number
  /** 明度倍率（0..2，1 = 不变）。 */
  lightness: number
}

export const DEFAULT_HSL: HslConfig = {
  enabled: false,
  hue: 0,
  range: 30,
  feather: 0.5,
  hueShift: 0,
  saturation: 1,
  lightness: 1,
}

/** HSL 是否为中性（不做任何改变）。 */
export function isNeutralHsl(h: HslConfig): boolean {
  return (
    !h.enabled ||
    (h.hueShift === 0 && h.saturation === 1 && h.lightness === 1)
  )
}

/** RGB(0..255) → HSL（H 0..360，S/L 0..1）。 */
export function rgbToHsl(r: number, g: number, b: number): { h: number; s: number; l: number } {
  const rn = r / 255
  const gn = g / 255
  const bn = b / 255
  const max = Math.max(rn, gn, bn)
  const min = Math.min(rn, gn, bn)
  const l = (max + min) / 2
  const d = max - min

  if (d === 0) {
    // 灰色：色相无定义，取 0；饱和度为 0
    return { h: 0, s: 0, l }
  }

  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min)

  let h: number
  if (max === rn) {
    h = ((gn - bn) / d + (gn < bn ? 6 : 0)) * 60
  } else if (max === gn) {
    h = ((bn - rn) / d + 2) * 60
  } else {
    h = ((rn - gn) / d + 4) * 60
  }
  return { h, s, l }
}

/** HSL → RGB(0..255)。 */
export function hslToRgb(h: number, s: number, l: number): { r: number; g: number; b: number } {
  const hh = ((h % 360) + 360) % 360
  const sn = Math.max(0, Math.min(1, s))
  const ln = Math.max(0, Math.min(1, l))

  if (sn === 0) {
    const v = ln * 255
    return { r: v, g: v, b: v }
  }

  const q = ln < 0.5 ? ln * (1 + sn) : ln + sn - ln * sn
  const p = 2 * ln - q
  const hk = hh / 360

  const conv = (t: number): number => {
    let tt = t
    if (tt < 0) tt += 1
    if (tt > 1) tt -= 1
    if (tt < 1 / 6) return p + (q - p) * 6 * tt
    if (tt < 1 / 2) return q
    if (tt < 2 / 3) return p + (q - p) * (2 / 3 - tt) * 6
    return p
  }

  return {
    r: conv(hk + 1 / 3) * 255,
    g: conv(hk) * 255,
    b: conv(hk - 1 / 3) * 255,
  }
}

/**
 * 色相在环上的**最短距离**（0..180）。
 *
 * 色相是环形量：350° 与 10° 只差 20°，直接相减会得到 340。用环形距离
 * 才能让"红色"这个中心同时覆盖 350..360 与 0..10 两侧 —— 否则调红色时
 * 只会作用到一半（分界线正好落在红色中间）。
 */
export function hueDistance(a: number, b: number): number {
  const d = Math.abs(((a - b) % 360) + 360) % 360
  return d > 180 ? 360 - d : d
}

/**
 * 某个色相受当前 HSL 配置影响的权重（0..1）。
 *
 * 带宽内为 1，带宽外为 0，`feather` 决定过渡的平滑程度：
 * `feather = 1` 时从中心向外线性衰减到带宽边缘，`feather = 0` 时硬切。
 */
export function hslWeight(hue: number, cfg: HslConfig): number {
  if (!cfg.enabled) {
    return 0
  }
  const range = Math.max(1, Math.min(180, cfg.range))
  const d = hueDistance(hue, cfg.hue)
  if (d >= range) {
    return 0
  }
  if (cfg.feather <= 0) {
    return 1
  }
  // 从中心到边缘的归一化距离，按 feather 系数衰减
  const t = d / range
  return Math.max(0, 1 - t * cfg.feather)
}

/**
 * 对像素数据应用 HSL 精细调色（**就地修改**）。
 *
 * # 为什么按色相选择
 *
 * 整图调色（`FilterConfig`）改不了"只让天空更蓝、别动草地"。按色相筛选后，
 * 只有落在目标色相范围内的像素被改，其余原样 —— 这是专业调色的基本能力。
 *
 * # 为什么在中性像素上直接跳过
 *
 * 灰度像素（S≈0）的色相无定义，若参与计算会被随机染色（值由浮点误差决定）。
 * 所以低饱和像素的权重归零，保持灰色不变。
 */
export function applyHslFilters(data: Uint8ClampedArray, cfg: HslConfig): void {
  if (isNeutralHsl(cfg)) {
    return
  }
  const hueShift = cfg.hueShift
  const satMul = cfg.saturation
  const lightMul = cfg.lightness

  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] === 0) {
      continue
    }
    const r = data[i]
    const g = data[i + 1]
    const b = data[i + 2]

    const { h, s, l } = rgbToHsl(r, g, b)
    // 饱和度极低的像素色相无意义，参与计算会被浮点误差随机染色
    if (s < 0.02) {
      continue
    }

    const w = hslWeight(h, cfg)
    if (w <= 0) {
      continue
    }

    const nh = h + hueShift * w
    const ns = Math.max(0, Math.min(1, s * (1 + (satMul - 1) * w)))
    const nl = Math.max(0, Math.min(1, l * (1 + (lightMul - 1) * w)))

    const out = hslToRgb(nh, ns, nl)
    // 按权重在"原色"与"调整后"之间插值 —— 羽化的核心，
    // 直接写 out 会让边界出现硬切（色带）
    data[i] = r + (out.r - r) * w
    data[i + 1] = g + (out.g - g) * w
    data[i + 2] = b + (out.b - b) * w
  }
}

/**
 * 对像素数据应用锐化（3x3 反锐化掩模）。
 *
 * # 为什么单独一遍
 *
 * 锐化是**空间**滤波：每个像素要用到邻居的值。若和颜色滤镜混在一遍里做，
 * 邻居的值可能是"已改过的"或"没改过的"——取决于遍历顺序，结果不可预测。
 * 分两遍：先做完所有逐像素的颜色变换，再统一做邻域运算。
 *
 * # 边界处理
 *
 * 边缘像素取不到完整 3x3 邻域，直接**跳过不处理**。用"复制边缘"补齐也能做，
 * 但会在一圈边上产生轻微光晕，而跳过只是最外圈略不锐 —— 后者更难察觉。
 */
export function applySharpen(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  amount: number,
): void {
  const a = Math.max(0, Math.min(1, amount))
  if (a <= 0 || width < 3 || height < 3) {
    return
  }

  // 中心权重随强度增长：a=1 时 5，a→0 时 1
  const center = 1 + 4 * a
  const side = -a

  // 需要读原始值：就地修改会让下一次采样读到已处理的值，相当于累积多次锐化
  const src = new Uint8ClampedArray(data)

  for (let y = 1; y < height - 1; y++) {
    for (let x = 1; x < width - 1; x++) {
      const i = (y * width + x) * 4
      const up = i - width * 4
      const down = i + width * 4

      for (let c = 0; c < 3; c++) {
        const v =
          src[i + c] * center +
          (src[up + c] + src[down + c] + src[i - 4 + c] + src[i + 4 + c]) * side
        data[i + c] = v
      }
    }
  }
}

/** 滤镜预设：一键应用一组参数。 */
export interface FilterPreset {
  id: string
  label: string
  config: FilterConfig
}

export const FILTER_PRESETS: FilterPreset[] = [
  { id: 'original', label: '原图', config: { ...NEUTRAL_FILTER } },
  {
    id: 'bright',
    label: '明亮',
    config: { ...NEUTRAL_FILTER, brightness: 1.15, contrast: 1.05 },
  },
  {
    id: 'warm',
    label: '暖阳',
    config: { ...NEUTRAL_FILTER, temperature: 0.5, brightness: 1.05 },
  },
  {
    id: 'cool',
    label: '清冷',
    config: { ...NEUTRAL_FILTER, temperature: -0.5, contrast: 1.08 },
  },
  {
    id: 'vivid',
    label: '鲜艳',
    config: { ...NEUTRAL_FILTER, saturation: 1.4, contrast: 1.1 },
  },
  {
    id: 'mono',
    label: '黑白',
    config: { ...NEUTRAL_FILTER, saturation: 0, contrast: 1.1 },
  },
  {
    id: 'fade',
    label: '复古',
    config: { ...NEUTRAL_FILTER, fade: 0.5, saturation: 0.85, temperature: 0.2 },
  },
  {
    id: 'sharp',
    label: '锐利',
    config: { ...NEUTRAL_FILTER, sharpen: 0.6, contrast: 1.05 },
  },
]

// ==================== 拼图排版 ====================

/** 拼图版式。 */
export type CollageLayout =
  | 'h' // 横向并排
  | 'v' // 纵向堆叠
  | 'grid' // 网格
  | 'grid2' // 上下两行（每行两张）
  | 'grid3' // 上一下二（主图 + 两张小图）
  | 'h3' // 横向三张
  | 'v3' // 纵向三张

/** 单元格（相对画布的比例坐标 0..1，便于按任意分辨率等比渲染）。 */
export interface CollageCell {
  x: number
  y: number
  w: number
  h: number
}

/** 每张图在拼图中的位置与尺寸。 */
export interface CollageSlot {
  /** 源图索引（对应输入数组）。 */
  index: number
  /** 目标矩形（**像素**坐标，已在最终画布尺寸下算好）。 */
  rect: Rect
}

/** 拼图配置。 */
export interface CollageConfig {
  layout: CollageLayout
  /** 图片之间的间隔（像素，相对最终画布）。 */
  gap: number
  /** 外边框留白（像素）。 */
  padding: number
  /** 画布底色。 */
  background: string
  /** 圆角半径（像素）。 */
  radius: number
  /** 输出画布宽度（高度按版式推算）。 */
  outputWidth: number
}

export const DEFAULT_COLLAGE: CollageConfig = {
  layout: 'h',
  gap: 8,
  padding: 8,
  background: '#ffffff',
  radius: 0,
  outputWidth: 1200,
}

/**
 * 版式的**单元格定义**（比例坐标）。
 *
 * 返回的是"每张图占画布哪个比例区域"，与图片数量、实际像素无关 ——
 * 这样同一套定义能适配任意输出尺寸，且可被精确测试。
 *
 * 超出定义数量的图片会被**忽略**（由调用方决定是否提示用户）。
 */
export function collageCells(layout: CollageLayout): CollageCell[] {
  const full: CollageCell = { x: 0, y: 0, w: 1, h: 1 }

  switch (layout) {
    case 'h':
      // 横向并排：每张占等宽的一列
      return [full] // `h` 的列数由图片数量决定，见 collageSlots
    case 'v':
      return [full] // 同上

    case 'grid':
      // 2x2 网格
      return [
        { x: 0, y: 0, w: 0.5, h: 0.5 },
        { x: 0.5, y: 0, w: 0.5, h: 0.5 },
        { x: 0, y: 0.5, w: 0.5, h: 0.5 },
        { x: 0.5, y: 0.5, w: 0.5, h: 0.5 },
      ]

    case 'grid2':
      // 上下两行，每行两张（与 grid 的排布相同，保留为独立版式以便将来区分）
      return [
        { x: 0, y: 0, w: 0.5, h: 0.5 },
        { x: 0.5, y: 0, w: 0.5, h: 0.5 },
        { x: 0, y: 0.5, w: 0.5, h: 0.5 },
        { x: 0.5, y: 0.5, w: 0.5, h: 0.5 },
      ]

    case 'grid3':
      // 上一下二：上方整宽，下方左右各一
      return [
        { x: 0, y: 0, w: 1, h: 0.5 },
        { x: 0, y: 0.5, w: 0.5, h: 0.5 },
        { x: 0.5, y: 0.5, w: 0.5, h: 0.5 },
      ]

    case 'h3':
      return [
        { x: 0, y: 0, w: 1 / 3, h: 1 },
        { x: 1 / 3, y: 0, w: 1 / 3, h: 1 },
        { x: 2 / 3, y: 0, w: 1 / 3, h: 1 },
      ]

    case 'v3':
      return [
        { x: 0, y: 0, w: 1, h: 1 / 3 },
        { x: 0, y: 1 / 3, w: 1, h: 1 / 3 },
        { x: 0, y: 2 / 3, w: 1, h: 1 / 3 },
      ]
  }
}

/**
 * 计算所有图片的目标矩形（像素坐标）。
 *
 * # 为什么分两步（先比例、后像素）
 *
 * 比例定义（`collageCells`）是**版式的本质**，与输出尺寸无关；
 * 像素换算还要叠加间隔与留白。分开后：
 * - 版式可独立测试（比例对不对）
 * - 换算可独立测试（间隔/留白算对没有）
 * 混在一起时，一个"间隙算错"的表现是"图片被裁掉一点"，很难归因。
 *
 * # 间隔的分配方式
 *
 * 间隔从**可用区域内部**扣除（先减去留白与总间隔，再等分剩余空间），
 * 而不是"每格宽度 = 画布宽/列数，然后各自内缩"。后者会让最外侧的图片
 * 距离画布边缘只有半个间隔，看起来不齐。
 */
export function collageSlots(
  layout: CollageLayout,
  count: number,
  canvasW: number,
  canvasH: number,
  cfg: CollageConfig,
): CollageSlot[] {
  if (count <= 0 || canvasW <= 0 || canvasH <= 0) {
    return []
  }

  const pad = Math.max(0, cfg.padding)
  const gap = Math.max(0, cfg.gap)

  // `h` / `v` 的行列数由图片数量决定，需单独处理
  if (layout === 'h' || layout === 'v') {
    const n = count
    if (layout === 'h') {
      // 横向：n 列，每列等宽，高度撑满可用区
      const cellW = (canvasW - pad * 2 - gap * (n - 1)) / n
      if (cellW <= 0) {
        return []
      }
      const slots: CollageSlot[] = []
      for (let i = 0; i < n; i++) {
        slots.push({
          index: i,
          rect: { x: pad + i * (cellW + gap), y: pad, w: cellW, h: canvasH - pad * 2 },
        })
      }
      return slots
    }
    // 纵向：n 行，每行等高
    const cellH = (canvasH - pad * 2 - gap * (n - 1)) / n
    if (cellH <= 0) {
      return []
    }
    const slots: CollageSlot[] = []
    for (let i = 0; i < n; i++) {
      slots.push({
        index: i,
        rect: { x: pad, y: pad + i * (cellH + gap), w: canvasW - pad * 2, h: cellH },
      })
    }
    return slots
  }

  // 其余版式按预定义比例换算
  const cells = collageCells(layout)
  // 统计**实际用到**的行列数，用于扣除间隔。
  // 不能简单用 2 —— `h3` 是 3 列、`grid3` 是 2 列 2 行，硬编码会算错间隔。
  const xs = new Set(cells.map((c) => c.x))
  const ys = new Set(cells.map((c) => c.y))
  const cols = xs.size
  const rows = ys.size

  const innerW = canvasW - pad * 2 - gap * Math.max(0, cols - 1)
  const innerH = canvasH - pad * 2 - gap * Math.max(0, rows - 1)
  if (innerW <= 0 || innerH <= 0) {
    return []
  }

  const slots: CollageSlot[] = []
  for (let i = 0; i < Math.min(count, cells.length); i++) {
    const c = cells[i]
    // 比例坐标 → 像素：先算"第几列/第几行"，避免用 c.x/c.y 直接乘
    // （那样会把间隔也算进比例里，导致位置漂移）
    const colIdx = Math.round(c.x * cols)
    const rowIdx = Math.round(c.y * rows)
    slots.push({
      index: i,
      rect: {
        x: pad + colIdx * (innerW / cols + gap),
        y: pad + rowIdx * (innerH / rows + gap),
        w: (innerW / cols) * (c.w * cols),
        h: (innerH / rows) * (c.h * rows),
      },
    })
  }
  return slots
}

/**
 * 由版式与图片数量推算画布尺寸。
 *
 * 用户只填**宽度**，高度按版式与图片内容推算 —— 让用户同时填宽高很容易
 * 得到拉伸变形的结果，而"只定一个维度"能从根上避免这个问题。
 *
 * 单张图的高度由**第一张图**的宽高比决定（拼图里通常比例接近）。
 */
export function collageCanvasSize(
  layout: CollageLayout,
  count: number,
  cfg: CollageConfig,
  firstImageAspect: number,
): { w: number; h: number } {
  const w = Math.max(1, Math.round(cfg.outputWidth))
  if (count <= 0 || w <= 0) {
    return { w, h: w }
  }
  const aspect = firstImageAspect > 0 ? firstImageAspect : 1
  const pad = Math.max(0, cfg.padding)
  const gap = Math.max(0, cfg.gap)

  switch (layout) {
    case 'h': {
      // 每格宽度 = (W - 2pad - (n-1)gap) / n；高度 = 格宽 / 宽高比
      const cellW = (w - pad * 2 - gap * (count - 1)) / Math.max(1, count)
      return { w, h: Math.round(cellW / aspect + pad * 2) }
    }
    case 'v': {
      const innerW = w - pad * 2
      const rowH = innerW / aspect
      return { w, h: Math.round(rowH * count + gap * (count - 1) + pad * 2) }
    }
    case 'grid':
    case 'grid2': {
      const cellW = (w - pad * 2 - gap) / 2
      return { w, h: Math.round((cellW / aspect) * 2 + gap + pad * 2) }
    }
    case 'grid3': {
      const rowH = (w - pad * 2) / aspect
      const smallW = (w - pad * 2 - gap) / 2
      return { w, h: Math.round(rowH + (smallW / aspect) + gap + pad * 2) }
    }
    case 'h3': {
      const cellW = (w - pad * 2 - gap * 2) / 3
      return { w, h: Math.round(cellW / aspect + pad * 2) }
    }
    case 'v3': {
      const rowH = (w - pad * 2) / aspect
      return { w, h: Math.round(rowH * 3 + gap * 2 + pad * 2) }
    }
  }
}

/**
 * 绘制圆角矩形路径（供裁剪用）。
 *
 * `radius` 会被夹到不超过矩形短边的一半 —— 否则画出的圆角会互相穿插，
 * 形状会变成奇怪的多边形。
 */
export function roundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
): void {
  const r = Math.max(0, Math.min(radius, Math.min(w, h) / 2))
  ctx.beginPath()
  if (r === 0) {
    ctx.rect(x, y, w, h)
    return
  }
  ctx.moveTo(x + r, y)
  ctx.arcTo(x + w, y, x + w, y + h, r)
  ctx.arcTo(x + w, y + h, x, y + h, r)
  ctx.arcTo(x, y + h, x, y, r)
  ctx.arcTo(x, y, x + w, y, r)
  ctx.closePath()
}

// ==================== 水印 ====================

/** 水印位置（九宫格 + 平铺）。 */
export type WatermarkPosition =
  | 'top-left'
  | 'top-center'
  | 'top-right'
  | 'middle-left'
  | 'center'
  | 'middle-right'
  | 'bottom-left'
  | 'bottom-center'
  | 'bottom-right'
  | 'tile'

/** 水印配置。 */
export interface WatermarkConfig {
  enabled: boolean
  /** 文字内容（图片水印时不用）。 */
  text: string
  /** 水印类型。 */
  kind: 'text' | 'image'
  /** 图片水印的资源 id。 */
  imageAssetId: AssetId | null
  /** 位置。 */
  position: WatermarkPosition
  /**
   * 不透明度 0..1。
   *
   * 默认 0.6 而非 1：水印的用途是"声明来源"而不是"遮挡内容"，
   * 全不透明会盖住画面信息。
   */
  opacity: number
  /**
   * 相对尺寸。
   *
   * 对文字是**字号占短边的比例**，对图片是**宽度占短边的比例**。
   * 用比例而非绝对像素：同一套配置在预览（缩小）与导出（全分辨率）
   * 才能得到视觉一致的大小。
   */
  scale: number
  /** 文字颜色。 */
  color: string
  /** 旋转角度（度，0 = 水平）。平铺时通常设为 30 左右更自然。 */
  rotation: number
  /** 描边（提升浅色/复杂背景上的可读性）。 */
  stroke: boolean
  /** 描边颜色。 */
  strokeColor: string
}

export const DEFAULT_WATERMARK: WatermarkConfig = {
  enabled: false,
  text: 'SuperTool',
  kind: 'text',
  imageAssetId: null,
  position: 'bottom-right',
  opacity: 0.6,
  scale: 0.06,
  color: '#ffffff',
  rotation: 0,
  stroke: true,
  strokeColor: '#000000',
}

/**
 * 计算水印的锚点坐标（水印块的**左上角**）。
 *
 * `w`/`h` 是水印块尺寸，`cw`/`ch` 是画布尺寸，`margin` 是边距。
 *
 * 单独抽出来是因为九宫格定位的 offset 计算很容易写错
 * （尤其 `center` 与 `middle-*` 的区分），而它是纯数学、可精确验证。
 *
 * `tile` 位置返回 `null` —— 平铺不走单点定位，由调用方循环处理。
 */
export function watermarkAnchor(
  position: WatermarkPosition,
  w: number,
  h: number,
  cw: number,
  ch: number,
  margin: number,
): { x: number; y: number } | null {
  if (position === 'tile') {
    return null
  }

  // 三档水平位置
  const left = margin
  const centerX = (cw - w) / 2
  const right = cw - w - margin
  // 三档垂直位置
  const top = margin
  const centerY = (ch - h) / 2
  const bottom = ch - h - margin

  switch (position) {
    case 'top-left':
      return { x: left, y: top }
    case 'top-center':
      return { x: centerX, y: top }
    case 'top-right':
      return { x: right, y: top }
    case 'middle-left':
      return { x: left, y: centerY }
    case 'center':
      return { x: centerX, y: centerY }
    case 'middle-right':
      return { x: right, y: centerY }
    case 'bottom-left':
      return { x: left, y: bottom }
    case 'bottom-center':
      return { x: centerX, y: bottom }
    case 'bottom-right':
      return { x: right, y: bottom }
  }
}

/**
 * 平铺时每个水印块的锚点。
 *
 * # 为什么用"错行"布局
 *
 * 整齐的网格平铺容易被裁剪工具**整块避开**（只要沿网格线裁掉一行就行）。
 * 相邻行错开半个间距后，任何裁剪都会切到部分水印 —— 这是水印平铺的通用做法。
 *
 * # 为什么直接算而不是"铺满后裁剪"
 *
 * 计算锚点能保证**导出时按目标分辨率重算**，而不是把预览的平铺图放大 ——
 * 后者会让水印文字变模糊。
 */
export function watermarkTileAnchors(
  w: number,
  h: number,
  cw: number,
  ch: number,
  spacing: number,
): { x: number; y: number }[] {
  if (w <= 0 || h <= 0 || cw <= 0 || ch <= 0 || spacing <= 0) {
    return []
  }
  const out: { x: number; y: number }[] = []
  // 步长 = 水印尺寸 + 间距，保证块之间不重叠
  const stepX = w + spacing
  const stepY = h + spacing
  const cols = Math.ceil(cw / stepX) + 1
  const rows = Math.ceil(ch / stepY) + 1

  for (let r = 0; r < rows; r++) {
    // 奇数行右移半个步长 → 错行
    const offset = r % 2 === 1 ? stepX / 2 : 0
    for (let c = -1; c < cols; c++) {
      const x = c * stepX + offset
      const y = r * stepY
      // 完全在画布外的跳过（避免绘制无谓的内容）
      if (x + w < 0 || y + h < 0 || x > cw || y > ch) {
        continue
      }
      out.push({ x, y })
    }
  }
  return out
}

/**
 * 水印相对尺寸 → 实际像素尺寸。
 *
 * 基于**短边**而非宽或高：基于宽的话，同一配置在竖图上水印会比横图大得多。
 */
export function watermarkScaleToPixels(scale: number, cw: number, ch: number): number {
  const shortSide = Math.min(cw, ch)
  // 下限 1 像素：scale=0 时不能返回 0，否则字号为 0 会让 measureText 出怪值
  return Math.max(1, Math.round(shortSide * Math.max(0, scale)))
}

/**
 * 绘制水印（文字或图片）。
 *
 * # 为什么在最后一步画
 *
 * 水印必须盖在**所有内容之上**（背景、主体、滤镜之后）—— 否则会被后续
 * 绘制覆盖，或者被滤镜一起调色（白水印被调成粉色就很难看）。
 *
 * # 旋转的处理
 *
 * 逐块 `save → translate(中心) → rotate → 以中心为原点绘制 → restore`。
 * 若绕左上角旋转，水印会甩出很远（尤其平铺时大半跑到画布外）。
 *
 * # 平铺的尺寸推导
 *
 * 文字宽度只有画出来才知道（`measureText`）。所以先量一次拿到 w/h，
 * 再算锚点 —— 不能先算锚点再画。
 */
export function drawWatermark(
  ctx: CanvasRenderingContext2D,
  cw: number,
  ch: number,
  cfg: WatermarkConfig,
  resolve: AssetResolver,
): void {
  if (!cfg.enabled || cw <= 0 || ch <= 0) {
    return
  }

  // 边距：短边的 3%，与尺寸同样用比例以保证预览/导出一致
  const margin = Math.max(4, Math.round(Math.min(cw, ch) * 0.03))
  const size = watermarkScaleToPixels(cfg.scale, cw, ch)
  const opacity = Math.max(0, Math.min(1, cfg.opacity))
  if (opacity <= 0) {
    return
  }

  // 1) 量出水印块的尺寸
  let blockW = 0
  let blockH = 0
  let asset: ImageAsset | undefined

  if (cfg.kind === 'image') {
    asset = resolve(cfg.imageAssetId)
    if (!asset) {
      return
    }
    // 图片水印的 `scale` 表示目标宽度占短边的比例
    blockW = size
    blockH = asset.height > 0 ? (size * asset.height) / asset.width : size
  } else {
    const text = cfg.text.trim()
    if (!text) {
      return
    }
    ctx.save()
    ctx.font = watermarkFont(size)
    const m = ctx.measureText(text)
    // actualBoundingBox 在部分环境缺失，回退到字号估算
    const ascent = m.actualBoundingBoxAscent ?? size * 0.8
    const descent = m.actualBoundingBoxDescent ?? size * 0.2
    blockW = m.width
    blockH = ascent + descent
    ctx.restore()
    if (blockW <= 0 || blockH <= 0) {
      return
    }
  }

  // 2) 求锚点
  let anchors: { x: number; y: number }[]
  if (cfg.position === 'tile') {
    // 平铺间距：块尺寸的 60%，疏密适中
    const spacing = Math.max(blockW, blockH) * 0.6
    anchors = watermarkTileAnchors(blockW, blockH, cw, ch, spacing)
  } else {
    const a = watermarkAnchor(cfg.position, blockW, blockH, cw, ch, margin)
    anchors = a ? [a] : []
  }

  if (anchors.length === 0) {
    return
  }

  // 3) 逐块绘制
  ctx.save()
  ctx.globalAlpha = opacity
  const rad = (cfg.rotation * Math.PI) / 180

  for (const { x, y } of anchors) {
    ctx.save()
    // 绕**水印块中心**旋转，而不是左上角（后者会把水印甩出画布）
    ctx.translate(x + blockW / 2, y + blockH / 2)
    if (rad !== 0) {
      ctx.rotate(rad)
    }

    if (cfg.kind === 'image' && asset) {
      ctx.drawImage(asset.source, -blockW / 2, -blockH / 2, blockW, blockH)
    } else {
      ctx.font = watermarkFont(size)
      ctx.textAlign = 'center'
      ctx.textBaseline = 'middle'
      if (cfg.stroke) {
        // 描边宽度按字号比例：固定像素在极小/极大字号下都会失衡
        ctx.lineWidth = Math.max(1, size * 0.08)
        ctx.strokeStyle = cfg.strokeColor
        // miterLimit 调低避免尖角溢出（细笔画的字尤其明显）
        ctx.miterLimit = 2
        ctx.strokeText(cfg.text.trim(), 0, 0)
      }
      ctx.fillStyle = cfg.color
      ctx.fillText(cfg.text.trim(), 0, 0)
    }
    ctx.restore()
  }

  ctx.restore()
}

/** 水印文字字体串（与字号分离，便于统一调整字重与字体族）。 */
function watermarkFont(size: number): string {
  return `600 ${size}px -apple-system, "PingFang SC", "Microsoft YaHei", system-ui, sans-serif`
}

// ==================== 元素图层（文字 / 贴纸）====================

/**
 * 元素类型。
 *
 * 文字与贴纸在**渲染与交互上完全同构**（都是一个带位置/尺寸/旋转的块），
 * 差别只在内容来源（文字串 vs 图片）。合并成一个模型后，拖拽/缩放/旋转/层级
 * 只需实现一份 —— 分开写会出现"贴纸能旋转、文字不能"这类不一致。
 */
export type OverlayKind = 'text' | 'sticker'

/** 元素对齐方式（多行文字用；贴纸忽略）。 */
export type OverlayAlign = 'left' | 'center' | 'right'

/**
 * 叠加元素。
 *
 * # 为什么用"中心 + 宽度"而不是"左上角 + 宽高"
 *
 * 旋转必须绕元素中心，否则拖动旋转手柄时元素会大幅甩出画布。以中心为基准后，
 * 位置就是旋转的不动点；缩放时也天然"从中心向四周"生长，符合贴纸的直觉。
 *
 * # 为什么尺寸用**比例**而非像素
 *
 * 预览按 1600px 上限缩小、导出用全分辨率。若存绝对像素，同一配置在两个分辨率
 * 下大小完全不同（预览里占满画面，导出只剩一角）。比例（占画布宽）保证视觉一致。
 */
export interface OverlayElement {
  id: string
  kind: OverlayKind
  /** 中心位置（相对画布的比例 0..1）。 */
  x: number
  /** 中心位置（相对画布的比例 0..1）。 */
  y: number
  /**
   * 宽度占**画布宽**的比例（0..1）。
   *
   * 文字与贴纸共用同一语义：文字是先量出文本尺寸再按此宽度等比缩放，
   * 贴纸是直接按此宽度绘制。统一语义让缩放手柄对两者行为一致。
   */
  width: number
  /** 旋转角度（度，0 = 水平，顺时针为正）。 */
  rotation: number
  /** 不透明度 0..1。 */
  opacity: number

  // ---- 文字专用 ----
  text: string
  /**
   * 字号占**画布宽**的比例。
   *
   * 刻意不用 `width`：文字的宽度由内容与字号共同决定。若把字号绑到宽度上，
   * 用户改一个字就会连带把字号改掉（"一二三"与"一二三四五六七"宽度差一倍，
   * 同样的 width 会让后者字号只剩一半）。
   */
  fontSize: number
  color: string
  bold: boolean
  italic: boolean
  align: OverlayAlign
  stroke: boolean
  strokeColor: string

  // ---- 贴纸专用 ----
  /** 贴纸字符（emoji）。用字符而非图片资源：无需下载、可无限缩放不失真。 */
  emoji: string
}

/**
 * 元素默认值。
 *
 * 新增文字默认落在**画面中心偏下**：中心是视觉焦点，但完全正中会盖住主体脸部
 * （最常见的用途是给人物照加标题），偏下更少遮挡。
 */
export const DEFAULT_OVERLAY: Omit<OverlayElement, 'id'> = {
  kind: 'text',
  x: 0.5,
  y: 0.82,
  width: 0.6,
  rotation: 0,
  opacity: 1,
  text: '点击输入文字',
  fontSize: 0.08,
  color: '#ffffff',
  bold: true,
  italic: false,
  align: 'center',
  stroke: true,
  strokeColor: '#000000',
  emoji: '😀',
}

/** 元素尺寸下限/上限（占画布宽的比例）。拖手柄时夹住。 */
export const OVERLAY_MIN_WIDTH = 0.03
export const OVERLAY_MAX_WIDTH = 3

/** 文字元素的字体串（与字号分离，便于统一调整字重/字形/字体族）。 */
export function overlayFont(el: Pick<OverlayElement, 'bold' | 'italic'>, size: number): string {
  const style = el.italic ? 'italic ' : ''
  const weight = el.bold ? '700' : '400'
  return `${style}${weight} ${size}px -apple-system, "PingFang SC", "Microsoft YaHei", system-ui, sans-serif`
}

/** 把元素位置夹回画布内（允许少量超出，因为用户可能故意让元素出血）。 */
export function clampOverlayPos(x: number, y: number): { x: number; y: number } {
  // 允许 -0.1..1.1：完全不允许超出会让"贴边缘"变得很难操作
  const c = (v: number) => Math.max(-0.1, Math.min(1.1, v))
  return { x: c(x), y: c(y) }
}

/** 把元素宽度夹到合理范围。 */
export function clampOverlayWidth(w: number): number {
  return Math.max(OVERLAY_MIN_WIDTH, Math.min(OVERLAY_MAX_WIDTH, w))
}

/**
 * 文字元素的绘制尺寸（**像素**，在给定画布尺寸下）。
 *
 * # 缩放模型：手柄定"边界"，字号被"挤"出来
 *
 * 字号由 `fontSize` 独立控制（改文字内容不该改变字号）。当用户拖动缩放手柄时，
 * 我们不直接改字号，而是改 `width` 作为**目标边界**：最终以
 * `scale = width / naturalWidth` 缩放字号与行高。
 *
 * 这样"拖手柄改变大小"与"改字号输入框"互不干扰，且两者视觉上都"所见即所得"。
 * `width` 为 0 时视为"自动"（按字号自然排布），用于刚创建还没拖过的元素。
 *
 * 返回值中的 `w`/`h` 是**缩放后**的尺寸（绘制与手柄定位都用它）。
 */
export function overlayTextMetrics(
  el: OverlayElement,
  cw: number,
  ch: number,
  measure: (font: string, text: string) => number,
): { w: number; h: number; fontPx: number; lineHeight: number } {
  const baseFont = Math.max(1, cw * Math.max(0, el.fontSize))
  const font = overlayFont(el, baseFont)
  // 空文本不能返回 0 尺寸：0 会让元素的手柄完全重合、再也拖不回来
  const lines = el.text.split('\n').length > 0 ? el.text.split('\n') : [' ']
  const naturalW = Math.max(...lines.map((l) => measure(font, l || ' ')), 1)
  const naturalH = baseFont * 1.25 * lines.length

  // width <= 0 → 自动（按字号）
  const targetW = el.width > 0 ? cw * el.width : naturalW
  // 等比缩放：以宽度为准。极小的自然宽（如单个空格）不能让 scale 爆炸
  const scale = naturalW > 0 ? targetW / naturalW : 1
  const fontPx = Math.max(1, baseFont * scale)
  const lineHeight = fontPx * 1.25
  return {
    w: Math.max(1, naturalW * scale),
    h: Math.max(1, naturalH * scale),
    fontPx,
    lineHeight,
  }
}

/**
 * 贴纸元素的绘制尺寸（像素）。
 *
 * 贴纸是近正方形字符块（emoji 的宽高比≈1:1），高度 = 宽度。
 * 字号取宽度的 0.9：emoji 字形自带内边距，取满会让相邻贴纸视觉上"挨在一起"。
 */
export function overlayStickerMetrics(
  el: OverlayElement,
  cw: number,
): { w: number; h: number; fontPx: number } {
  const w = Math.max(1, cw * Math.max(0, el.width))
  return { w, h: w, fontPx: Math.max(1, Math.round(w * 0.9)) }
}

/**
 * 元素在画布上的包围盒（像素）。
 *
 * **未旋转**的包围盒 —— 旋转由绘制与手柄各自处理。抽出来是为了让
 * "点选命中测试"与"手柄定位"用同一份计算，避免两处不一致。
 */
export function overlayBox(
  el: OverlayElement,
  cw: number,
  ch: number,
  measure: (font: string, text: string) => number,
): Rect {
  let w: number
  let h: number
  if (el.kind === 'sticker') {
    const m = overlayStickerMetrics(el, cw)
    w = m.w
    h = m.h
  } else {
    const m = overlayTextMetrics(el, cw, ch, measure)
    w = m.w
    h = m.h
  }
  const cx = el.x * cw
  const cy = el.y * ch
  return { x: cx - w / 2, y: cy - h / 2, w, h }
}

/** 旋转一个点（绕原点）。 */
function rotatePoint(px: number, py: number, rad: number): { x: number; y: number } {
  const cos = Math.cos(rad)
  const sin = Math.sin(rad)
  return { x: px * cos - py * sin, y: px * sin + py * cos }
}

/**
 * 命中测试：点 `(px, py)`（画布像素坐标）是否落在元素上。
 *
 * # 为什么要反旋转
 *
 * 元素旋转后是斜的，直接比较包围盒会把"角落的空白"也算作命中。
 * 把**点**绕元素中心反向旋转后，问题就退化成未旋转的矩形比较 —— 精确且简单。
 *
 * # 为什么要放大判定区
 *
 * 手指/鼠标不可能精确点中细线条文字。按 `pad` 像素外扩判定区，
 * 小元素的可点性会明显改善（专业编辑器都这么做）。
 */
export function hitTestOverlay(
  el: OverlayElement,
  px: number,
  py: number,
  cw: number,
  ch: number,
  measure: (font: string, text: string) => number,
  pad = 4,
): boolean {
  const box = overlayBox(el, cw, ch, measure)
  const cx = el.x * cw
  const cy = el.y * ch
  const rad = (-el.rotation * Math.PI) / 180
  const p = rotatePoint(px - cx, py - cy, rad)
  const hw = box.w / 2 + pad
  const hh = box.h / 2 + pad
  return Math.abs(p.x) <= hw && Math.abs(p.y) <= hh
}

/**
 * 由两个屏幕点算出旋转角度（供旋转手柄）。
 *
 * 结果规范到 **`[0, 360)`**，且以**正上方为 0°**（与用户"把元素转正"的直觉一致）。
 *
 * ⚠️ 必须用取模而不是"负数加 360"：`dx` 是极小的负数（-1e-16）时
 * `atan2` 会给出 -1e-16，加 360 得到恰好 360.0 —— 于是同一个正下方位置
 * 有时报 0°、有时报 360°，属性和手柄会看到两个不同的值。
 */
export function rotationFromPoints(
  cx: number,
  cy: number,
  px: number,
  py: number,
): number {
  const dx = px - cx
  const dy = py - cy
  // atan2(dx, -dy)：正上方（dx=0, dy<0）得 0，顺时针增长
  const deg = (Math.atan2(dx, -dy) * 180) / Math.PI
  return normalizeAngle(deg)
}

/** 角度归一到 `[0, 360)`。 */
export function normalizeAngle(deg: number): number {
  if (!Number.isFinite(deg)) {
    return 0
  }
  const d = deg % 360
  // 注意 `d` 可能是 -0（-360 % 360），加 360 会得到 360.0；
  // 用 `|| 0` 把 -0 归一成 0，再用取模兜住"恰好 360"的边界
  return (((d + 360) % 360) || 0) % 360
}

/**
 * 绘制一个元素（文字或贴纸）。
 *
 * # 顺序
 *
 * `save → translate(中心) → rotate → globalAlpha → 以中心为原点绘制 → restore`
 *
 * 绕**中心**旋转是硬性要求：绕左上角会把元素甩出画布（水印那里踩过同样的坑）。
 *
 * # 文字为什么逐行画
 *
 * 换行要手动处理（canvas 的 `fillText` 不认 `\n`）。多行还要按 `align` 水平对齐，
 * 且垂直方向要整体居中 —— 否则加一行会让整块元素向下漂移。
 */
export function drawOverlay(
  ctx: CanvasRenderingContext2D,
  el: OverlayElement,
  cw: number,
  ch: number,
  measure: (font: string, text: string) => number,
): void {
  if (cw <= 0 || ch <= 0) {
    return
  }
  const opacity = Math.max(0, Math.min(1, el.opacity))
  if (opacity <= 0) {
    return
  }
  // 完全透明的文字/没有内容的贴纸直接跳过
  if (el.kind === 'text' && !el.text.trim()) {
    return
  }
  if (el.kind === 'sticker' && !el.emoji) {
    return
  }

  const cx = el.x * cw
  const cy = el.y * ch

  ctx.save()
  ctx.translate(cx, cy)
  if (el.rotation !== 0) {
    ctx.rotate((el.rotation * Math.PI) / 180)
  }
  ctx.globalAlpha = opacity

  if (el.kind === 'sticker') {
    const m = overlayStickerMetrics(el, cw)
    // 贴纸也按对齐绘制（emoji 在不同平台基线差异大，用 middle 最稳）
    ctx.font = `${m.fontPx}px -apple-system, "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif`
    ctx.textAlign = 'center'
    ctx.textBaseline = 'middle'
    ctx.fillText(el.emoji, 0, 0)
  } else {
    const m = overlayTextMetrics(el, cw, ch, measure)
    const lines = el.text.split('\n')
    ctx.font = overlayFont(el, m.fontPx)
    ctx.textBaseline = 'middle'
    ctx.textAlign = 'center'

    // 多行整体垂直居中：第 i 行相对中心的偏移
    const total = m.lineHeight * lines.length
    const firstOffset = -total / 2 + m.lineHeight / 2

    lines.forEach((line, i) => {
      const oy = firstOffset + i * m.lineHeight
      // 水平对齐相对**元素中心**：left/right 用半宽偏移，center 为 0
      let ox = 0
      if (el.align !== 'center') {
        const lw = measure(ctx.font, line || ' ')
        const dx = lw / 2
        ox = el.align === 'left' ? -m.w / 2 + dx : m.w / 2 - dx
      }
      if (el.stroke) {
        ctx.lineWidth = Math.max(1, m.fontPx * 0.1)
        ctx.strokeStyle = el.strokeColor
        ctx.miterLimit = 2
        // join: round 让转角平滑，避免细笔画出现尖刺
        ctx.lineJoin = 'round'
        ctx.strokeText(line, ox, oy)
      }
      ctx.fillStyle = el.color
      ctx.fillText(line, ox, oy)
    })
  }

  ctx.restore()
}

/**
 * 依次绘制元素图层。
 *
 * 数组顺序即 z-order（后面的盖前面的）—— 与"图层列表从上到下"的直觉一致，
 * 所以列表 UI 里靠后的项应该显示在上面。
 */
export function drawOverlays(
  ctx: CanvasRenderingContext2D,
  list: OverlayElement[],
  cw: number,
  ch: number,
  measure: (font: string, text: string) => number,
): void {
  for (const el of list) {
    drawOverlay(ctx, el, cw, ch, measure)
  }
}

/** 内置贴纸库（emoji 分组）。 */
export const STICKER_GROUPS: { id: string; label: string; items: string[] }[] = [
  {
    id: 'face',
    label: '表情',
    items: ['😀', '😍', '🥰', '😎', '🤔', '😂', '😭', '😡', '😱', '🥳', '😴', '🤩', '😇', '🙃', '😜', '🤯'],
  },
  {
    id: 'heart',
    label: '爱心',
    items: ['❤️', '🧡', '💛', '💚', '💙', '💜', '🖤', '🤍', '💖', '💘', '💝', '💕', '💞', '💓', '❣️', '💔'],
  },
  {
    id: 'star',
    label: '星标',
    items: ['⭐', '🌟', '✨', '💫', '⚡', '🔥', '💥', '🎉', '🎊', '🏆', '👑', '💎', '🎯', '📍', '✅', '❗'],
  },
  {
    id: 'nature',
    label: '自然',
    items: ['🌸', '🌺', '🌻', '🌹', '🍀', '🌿', '🍁', '🌈', '☀️', '🌙', '☁️', '❄️', '🌊', '🦋', '🐾', '🍃'],
  },
  {
    id: 'life',
    label: '生活',
    items: ['☕', '🍰', '🍕', '🍎', '🎁', '📷', '🎵', '🎨', '💻', '📱', '🏠', '🚗', '✈️', '⛵', '🎈', '🍺'],
  },
  {
    id: 'arrow',
    label: '指示',
    items: ['👆', '👉', '👇', '👈', '↗️', '↘️', '↙️', '↖️', '➡️', '⬅️', '⬆️', '⬇️', '🔄', '🔍', '💬', '🔔'],
  },
]

/** 文字常用颜色的快捷预设。 */
export const TEXT_COLOR_PRESETS = [
  '#ffffff',
  '#000000',
  '#ef4444',
  '#f59e0b',
  '#10b981',
  '#3b82f6',
  '#8b5cf6',
  '#ec4899',
]

// ==================== 笔迹图层（画笔 / 马赛克 / 局部调整）====================

/**
 * 笔迹类型。
 *
 * # 为什么三种工具共用一条笔迹模型
 *
 * 它们的手势完全相同（按住拖动、经过的路径生效），差别只在"路径上的像素
 * 做什么运算"。共用模型后，笔刷大小/硬度/不透明度/撤销粒度只需实现一份。
 * 分开做会出现"画笔能调硬度、马赛克不能"这类无意义的不一致。
 *
 * - `brush`：在路径上涂颜色（自由绘制）
 * - `mosaic`：把路径覆盖的区域打成马赛克（隐私打码）
 * - `blur`：路径覆盖区域做高斯模糊（比马赛克柔和的遮挡）
 * - `region`：路径**框选**一个区域，对该区域整体应用一组滤镜/HSL 参数
 */
export type StrokeKind = 'brush' | 'mosaic' | 'blur' | 'region'

/** 笔迹上的一个点（**相对画布的比例坐标 0..1**）。 */
export interface StrokePoint {
  x: number
  y: number
}

/**
 * 一条笔迹。
 *
 * # 为什么存路径而不是"直接改像素"
 *
 * 存路径后：①撤销只需删一条记录，不用存整张位图快照；②**导出时按目标分辨率
 * 重放**，所以放大导出不会让笔迹变模糊（存像素的做法会）；③参数可后期调整
 * （改笔刷大小能让已有笔迹一起变）。代价是重放要重算，但只在渲染时发生一次。
 *
 * # 尺寸为什么用比例
 *
 * 与元素图层同理：预览按上限缩小、导出用全分辨率。存绝对像素会让同一笔迹
 * 在预览与导出里粗细不同。
 */
export interface Stroke {
  id: string
  kind: StrokeKind
  /** 路径点（比例坐标）。单点也应保留（点一下画一个点）。 */
  points: StrokePoint[]
  /** 笔刷半径占**画布宽**的比例（`region` 忽略）。 */
  size: number
  /**
   * 硬度 0..1（`brush`/`mosaic`/`blur` 用）。
   * 1 = 边缘锐利，0 = 从中心向外完全羽化。
   */
  hardness: number
  /** 不透明度 0..1。 */
  opacity: number
  /** 颜色（仅 `brush` 用）。 */
  color: string

  // ---- mosaic ----
  /** 马赛克块大小占**画布宽**的比例（0.005..0.2）。 */
  mosaicSize: number

  // ---- blur ----
  /** 模糊半径占**画布宽**的比例（0.002..0.05）。 */
  blurRadius: number

  // ---- region ----
  /**
   * 区域框（**比例坐标**，仅 `region` 用）。
   *
   * 刻意与 `points` 分开：区域的语义是"矩形范围"而不是"路径经过处"，
   * 让用户能拖出一个框再精调边距，比"涂抹出一片"精确得多。
   */
  region: Rect
  /** 区域要应用的滤镜参数（仅 `region` 用）。 */
  regionFilters: FilterConfig
  /** 区域要应用的 HSL 参数（仅 `region` 用）。 */
  regionHsl: HslConfig
}

/** 一条笔迹的默认参数。 */
export const DEFAULT_STROKE: Omit<Stroke, 'id' | 'kind'> = {
  points: [],
  size: 0.04,
  hardness: 0.8,
  opacity: 1,
  color: '#ff3b30',
  mosaicSize: 0.02,
  blurRadius: 0.008,
  region: { x: 0.25, y: 0.25, w: 0.5, h: 0.5 },
  regionFilters: { ...NEUTRAL_FILTER },
  regionHsl: { ...DEFAULT_HSL },
}

/** 笔刷尺寸的取值范围（占画布宽）。 */
export const STROKE_MIN_SIZE = 0.005
export const STROKE_MAX_SIZE = 0.5
/** 马赛克块大小的取值范围。 */
export const MOSAIC_MIN_SIZE = 0.004
export const MOSAIC_MAX_SIZE = 0.2
/** 模糊半径的取值范围。 */
export const BLUR_MIN_RADIUS = 0.001
export const BLUR_MAX_RADIUS = 0.05

/** 夹住笔刷尺寸。 */
export function clampStrokeSize(v: number): number {
  return Math.max(STROKE_MIN_SIZE, Math.min(STROKE_MAX_SIZE, v))
}

/**
 * 点到某条线段的距离。
 *
 * 用于「点一下画一个点」与「两次采样之间补点」——鼠标移动事件的采样是离散的，
 * 快速划动时两个采样点之间可能隔很远，不插值会画出一串断续的圆点而不是线。
 */
export function distToSegment(
  px: number,
  py: number,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
): number {
  const dx = x2 - x1
  const dy = y2 - y1
  const lenSq = dx * dx + dy * dy
  if (lenSq === 0) {
    return Math.hypot(px - x1, py - y1)
  }
  // 投影参数夹到 0..1，保证最近点落在线段内（而不是延长线上）
  let t = ((px - x1) * dx + (py - y1) * dy) / lenSq
  t = Math.max(0, Math.min(1, t))
  return Math.hypot(px - (x1 + t * dx), py - (y1 + t * dy))
}

/**
 * 路径在**任意画布尺寸**下需要覆盖的像素包围盒（含笔刷半径的外扩）。
 *
 * 抽出来是为了：预览与导出共用同一套"哪些像素要动"的判断，
 * 且能把重放限制在局部 —— 全图重算在大图上不可接受。
 */
export function strokeBounds(
  stroke: Stroke,
  cw: number,
  ch: number,
): Rect | null {
  if (cw <= 0 || ch <= 0) {
    return null
  }
  if (stroke.kind === 'region') {
    const r = stroke.region
    return {
      x: r.x * cw,
      y: r.y * ch,
      w: r.w * cw,
      h: r.h * ch,
    }
  }
  if (stroke.points.length === 0) {
    return null
  }
  const pad = cw * Math.max(0, stroke.size)
  let minX = Infinity
  let minY = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  for (const p of stroke.points) {
    const x = p.x * cw
    const y = p.y * ch
    minX = Math.min(minX, x)
    minY = Math.min(minY, y)
    maxX = Math.max(maxX, x)
    maxY = Math.max(maxY, y)
  }
  return {
    x: minX - pad,
    y: minY - pad,
    w: maxX - minX + pad * 2,
    h: maxY - minY + pad * 2,
  }
}

/**
 * 笔迹的"有效覆盖"判断：某个像素是否在笔迹范围内，以及在范围内的**强度**（0..1）。
 *
 * # 为什么要单独抽出来
 *
 * 三种工具都要这个判断（画什么颜色另说），而它是纯几何、可精确验证。
 * 强度用于硬度羽化与不透明度叠加 —— 写错会让笔迹出现硬边或整体过淡。
 *
 * # 硬度的语义
 *
 * 距路径中心 `d`、笔刷半径 `r`：
 * - `hardness = 1`：`d <= r` 全强度（硬边）
 * - `hardness = 0`：从中心线性衰减到 `r` 处归零
 * - 中间值：内圈 `r * hardness` 为全强度，之后线性衰减到 `r`
 */
export function strokeInfluence(
  stroke: Stroke,
  px: number,
  py: number,
  cw: number,
  ch: number,
): number {
  if (stroke.kind === 'region') {
    const r = stroke.region
    const x0 = r.x * cw
    const y0 = r.y * ch
    const x1 = (r.x + r.w) * cw
    const y1 = (r.y + r.h) * ch
    return px >= x0 && px <= x1 && py >= y0 && py <= y1 ? 1 : 0
  }

  const r = cw * Math.max(0, stroke.size)
  if (r <= 0 || stroke.points.length === 0) {
    return 0
  }

  // 求点到路径的**最短距离**（逐线段算，取最小）
  let d = Infinity
  if (stroke.points.length === 1) {
    const p = stroke.points[0]
    d = Math.hypot(px - p.x * cw, py - p.y * ch)
  } else {
    for (let i = 1; i < stroke.points.length; i++) {
      const a = stroke.points[i - 1]
      const b = stroke.points[i]
      d = Math.min(d, distToSegment(px, py, a.x * cw, a.y * ch, b.x * cw, b.y * ch))
    }
  }

  if (d >= r) {
    return 0
  }
  const hard = Math.max(0, Math.min(1, stroke.hardness))
  // 全强度内圈半径
  const inner = r * hard
  if (d <= inner) {
    return 1
  }
  // 内圈边缘 → 外边缘线性衰减
  const span = r - inner
  if (span <= 0) {
    return 1
  }
  return Math.max(0, 1 - (d - inner) / span)
}

/**
 * 把像素区域打成马赛克（**就地修改**）。
 *
 * # 实现：块内取平均再回填
 *
 * 平均而不是取左上角像素：取单点会让马赛克里出现不相关的杂色（尤其有噪点的
 * 照片），平均能保留区域的整体色调，看起来像"低分辨率版本"而不是"花屏"。
 *
 * # 为什么按 alpha 加权
 *
 * 透明/半透明区域（抠图后的背景）不该把透明像素的颜色也算进去 ——
 * 那会让马赛克的边缘发黑（透明像素的 RGB 通常是 0）。
 */
export function applyMosaic(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  blockSize: number,
): void {
  const bs = Math.max(2, Math.round(blockSize))
  if (width <= 0 || height <= 0) {
    return
  }

  for (let by = 0; by < height; by += bs) {
    for (let bx = 0; bx < width; bx += bs) {
      const x1 = Math.min(bx + bs, width)
      const y1 = Math.min(by + bs, height)
      let r = 0
      let g = 0
      let b = 0
      let a = 0
      let n = 0
      let alphaSum = 0

      for (let y = by; y < y1; y++) {
        for (let x = bx; x < x1; x++) {
          const i = (y * width + x) * 4
          const av = data[i + 3]
          // alpha 加权（见函数头说明）
          r += data[i] * av
          g += data[i + 1] * av
          b += data[i + 2] * av
          a += av
          alphaSum += av
          n++
        }
      }
      if (n === 0) {
        continue
      }
      const denom = alphaSum > 0 ? alphaSum : n
      const avgR = r / denom
      const avgG = g / denom
      const avgB = b / denom
      const avgA = a / n

      for (let y = by; y < y1; y++) {
        for (let x = bx; x < x1; x++) {
          const i = (y * width + x) * 4
          data[i] = avgR
          data[i + 1] = avgG
          data[i + 2] = avgB
          data[i + 3] = avgA
        }
      }
    }
  }
}

/**
 * 对像素区域做**盒式模糊**（就地修改）。
 *
 * # 为什么用盒式而不是真高斯
 *
 * 盒式（两次一维滑动窗口）是 O(n)，高斯卷积是 O(n·k²)。在浏览器主线程里
 * 对大图做真高斯会明显卡顿。盒式模糊**两次**（水平 + 垂直）的结果已经非常
 * 接近高斯（中心极限定理），肉眼几乎分辨不出，而快一个数量级。
 *
 * # 为什么读副本
 *
 * 水平方向的结果要作为垂直方向的输入，但直接就地写会让垂直方向读到"半成品"
 * 的水平结果 —— 实际上这正是正确做法（可分离卷积本就该这样）。
 * 真正需要副本的是**同一个方向内部**：滑动窗口求和时不能读到已改的像素。
 * 这里用副本简化实现，代价是一份内存。
 */
export function applyBoxBlur(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  radius: number,
): void {
  const r = Math.max(1, Math.round(radius))
  // 只有宽度和高度都 <= 1 才无事可做。
  //
  // ⚠️ 不能写成 `width <= 1 || height <= 1`：那会让 1 像素高的细长区域
  // **完全不被模糊**。用户用笔刷在窄条上涂模糊时会发现"没反应"。
  // 两个方向各自判断（某方向只有 1 像素就跳过该方向）才对。
  if (width <= 0 || height <= 0) {
    return
  }
  if (width === 1 && height === 1) {
    return
  }

  const src = new Float32Array(width * height * 4)
  for (let i = 0; i < src.length; i++) {
    src[i] = data[i]
  }

  // 水平方向
  const tmp = new Float32Array(width * height * 4)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const o = (y * width + x) * 4
      let sumR = 0
      let sumG = 0
      let sumB = 0
      let sumA = 0
      let n = 0
      for (let k = -r; k <= r; k++) {
        // 夹到边界（"复制边缘"在视觉上比"跳过"更自然，不会在边上变暗）
        const sx = Math.max(0, Math.min(width - 1, x + k))
        const si = (y * width + sx) * 4
        sumR += src[si]
        sumG += src[si + 1]
        sumB += src[si + 2]
        sumA += src[si + 3]
        n++
      }
      tmp[o] = sumR / n
      tmp[o + 1] = sumG / n
      tmp[o + 2] = sumB / n
      tmp[o + 3] = sumA / n
    }
  }

  // 垂直方向
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const o = (y * width + x) * 4
      let sumR = 0
      let sumG = 0
      let sumB = 0
      let sumA = 0
      let n = 0
      for (let k = -r; k <= r; k++) {
        const sy = Math.max(0, Math.min(height - 1, y + k))
        const si = (sy * width + x) * 4
        sumR += tmp[si]
        sumG += tmp[si + 1]
        sumB += tmp[si + 2]
        sumA += tmp[si + 3]
        n++
      }
      data[o] = sumR / n
      data[o + 1] = sumG / n
      data[o + 2] = sumB / n
      data[o + 3] = sumA / n
    }
  }
}

/**
 * 重放一条笔迹（就地修改像素）。
 *
 * # 为什么先算影响图再应用
 *
 * 三种工具都需要"每个像素的强度"，而算强度是纯几何。先算一遍强度图，
 * 之后各工具只消费它 —— 避免在每个像素上重复算最短距离（那是 O(点数)，
 * 大路径会慢到不可用）。
 *
 * # mosaic / blur 为什么要"先复制原图"
 *
 * 马赛克与模糊是**邻域**运算：就地修改会让后面处理的像素读到已改的值。
 * 所以先把要动的区域抠出来做运算，再按强度混回去。
 */
export function applyStroke(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  stroke: Stroke,
  cw: number,
  ch: number,
): void {
  const bounds = strokeBounds(stroke, cw, ch)
  if (!bounds || width <= 0 || height <= 0 || cw <= 0 || ch <= 0) {
    return
  }
  // 画布尺寸与像素尺寸的比例（预览 1:1，导出可能不是）
  const scaleX = width / cw
  const scaleY = height / ch

  // 夹到画布内（负坐标会让 getImageData 抛错）
  const x0 = Math.max(0, Math.floor(bounds.x * scaleX))
  const y0 = Math.max(0, Math.floor(bounds.y * scaleY))
  const x1 = Math.min(width, Math.ceil((bounds.x + bounds.w) * scaleX))
  const y1 = Math.min(height, Math.ceil((bounds.y + bounds.h) * scaleY))
  const bw = x1 - x0
  const bh = y1 - y0
  if (bw <= 0 || bh <= 0) {
    return
  }

  const opacity = Math.max(0, Math.min(1, stroke.opacity))
  if (opacity <= 0) {
    return
  }

  // 把局部区域抠出来（后续的邻域运算在副本上做）
  const patch = new Uint8ClampedArray(bw * bh * 4)
  for (let y = 0; y < bh; y++) {
    for (let x = 0; x < bw; x++) {
      const src = ((y0 + y) * width + (x0 + x)) * 4
      const dst = (y * bw + x) * 4
      patch[dst] = data[src]
      patch[dst + 1] = data[src + 1]
      patch[dst + 2] = data[src + 2]
      patch[dst + 3] = data[src + 3]
    }
  }

  // 邻域类工具的"运算结果"（在副本上算）
  if (stroke.kind === 'mosaic') {
    applyMosaic(patch, bw, bh, cw * stroke.mosaicSize * scaleX)
  } else if (stroke.kind === 'blur') {
    applyBoxBlur(patch, bw, bh, cw * stroke.blurRadius * scaleX)
  } else if (stroke.kind === 'region') {
    // 区域：先按整体滤镜/HSL 处理副本，再按权重混回
    applyColorFilters(patch, stroke.regionFilters)
    if (stroke.regionFilters.sharpen > 0) {
      applySharpen(patch, bw, bh, stroke.regionFilters.sharpen)
    }
    applyHslFilters(patch, stroke.regionHsl)
  }

  // 目标颜色（仅 brush 用）
  const brushRgb = parseHexColor(stroke.color)

  // 按权重把结果混回原图
  for (let y = 0; y < bh; y++) {
    for (let x = 0; x < bw; x++) {
      // 换算回"逻辑坐标"（比例坐标 → 画布像素）供 strokeInfluence 使用
      const lx = (x0 + x) / scaleX
      const ly = (y0 + y) / scaleY
      const w = strokeInfluence(stroke, lx, ly, cw, ch) * opacity
      if (w <= 0) {
        continue
      }
      const dst = ((y0 + y) * width + (x0 + x)) * 4
      const sp = (y * bw + x) * 4

      if (stroke.kind === 'brush') {
        // 涂色：按权重向目标色插值（alpha 保持在原值上不透明化，
        // 否则在透明背景上刷一笔会出现"半透明色块浮在空中"）
        data[dst] = data[dst] + (brushRgb.r - data[dst]) * w
        data[dst + 1] = data[dst + 1] + (brushRgb.g - data[dst + 1]) * w
        data[dst + 2] = data[dst + 2] + (brushRgb.b - data[dst + 2]) * w
      } else {
        // 其余工具：结果已在 patch 里算好，按权重混回
        data[dst] = data[dst] + (patch[sp] - data[dst]) * w
        data[dst + 1] = data[dst + 1] + (patch[sp + 1] - data[dst + 1]) * w
        data[dst + 2] = data[dst + 2] + (patch[sp + 2] - data[dst + 2]) * w
        data[dst + 3] = data[dst + 3] + (patch[sp + 3] - data[dst + 3]) * w
      }
    }
  }
}

/** 解析 `#rrggbb` / `#rgb` 颜色。非法输入回退到黑色（而不是 NaN → 静默不画）。 */
export function parseHexColor(hex: string): { r: number; g: number; b: number } {
  const s = (hex || '').trim().replace(/^#/, '')
  if (s.length === 3) {
    const r = parseInt(s[0] + s[0], 16)
    const g = parseInt(s[1] + s[1], 16)
    const b = parseInt(s[2] + s[2], 16)
    if (!Number.isNaN(r) && !Number.isNaN(g) && !Number.isNaN(b)) {
      return { r, g, b }
    }
  } else if (s.length === 6) {
    const r = parseInt(s.slice(0, 2), 16)
    const g = parseInt(s.slice(2, 4), 16)
    const b = parseInt(s.slice(4, 6), 16)
    if (!Number.isNaN(r) && !Number.isNaN(g) && !Number.isNaN(b)) {
      return { r, g, b }
    }
  }
  return { r: 0, g: 0, b: 0 }
}

/** 依次重放多条笔迹。 */
export function applyStrokes(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  strokes: Stroke[],
  cw: number,
  ch: number,
): void {
  for (const s of strokes) {
    applyStroke(data, width, height, s, cw, ch)
  }
}

/**
 * 把一串原始采样点**自适应补点**，让快速划动不会画成断续圆点。
 *
 * # 为什么按"最大间距"而不是固定插值
 *
 * 采样点疏密取决于设备与移动速度（鼠标事件频率固定，手快则间距大）。
 * 按"相邻点间距不超过笔刷半径的一半"补点，能保证任何速度下笔迹都是连续的，
 * 且慢速划动时不会产生大量冗余点（那是固定步长插值的问题）。
 */
export function densifyPoints(
  points: StrokePoint[],
  distance: number,
  cw: number,
  ch: number,
): StrokePoint[] {
  if (points.length < 2 || distance <= 0) {
    return points
  }
  const out: StrokePoint[] = [points[0]]
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1]
    const b = points[i]
    const ax = a.x * cw
    const ay = a.y * ch
    const bx = b.x * cw
    const by = b.y * ch
    const d = Math.hypot(bx - ax, by - ay)
    const steps = Math.ceil(d / distance)
    for (let k = 1; k <= steps; k++) {
      const t = k / steps
      out.push({ x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t })
    }
  }
  return out
}

/** 画笔常用颜色。 */
export const BRUSH_COLOR_PRESETS = [
  '#ff3b30',
  '#ff9500',
  '#ffcc00',
  '#34c759',
  '#007aff',
  '#af52de',
  '#ffffff',
  '#000000',
]

// ==================== 美颜（磨皮 / 液化）====================

/**
 * 磨皮配置。
 *
 * # 为什么用「保边滤波」而不是「肤色检测 + 模糊」
 *
 * 肤色检测（按色相范围筛选）看起来更"美颜"，但极易误伤：暖色调背景、
 * 木色家具、夕阳、土黄墙壁都会被判成肤色并一起被磨平。而保边滤波
 * （保留边缘的平滑）**不需要知道哪里是脸** —— 它只磨"平坦区域"，
 * 眼睛、头发、轮廓这些有细节的地方自然被保留。风景照、物体照同样适用。
 *
 * # 参数语义
 *
 * - `enabled`：是否启用
 * - `strength`：磨皮强度 0..1（控制平滑结果与原图的混合比例）
 * - `radius`：平滑半径（占画布宽的比例）。越大越"柔"，也越慢
 * - `preserveEdges`：保边程度 0..1。越高越只磨平坦区（推荐 0.7 以上）
 * - `texture`：纹理保留 0..1。磨皮后叠加回一部分原图的高频细节，
 *   避免"塑料脸"（这是美颜与"糊掉"的分界线）
 */
export interface SmoothConfig {
  enabled: boolean
  strength: number
  radius: number
  preserveEdges: number
  texture: number
}

export const DEFAULT_SMOOTH: SmoothConfig = {
  enabled: false,
  strength: 0.6,
  // 占画布宽 0.8%：对 1000px 宽的图约 8px 半径，正好覆盖毛孔/细纹尺度
  radius: 0.008,
  preserveEdges: 0.75,
  texture: 0.3,
}

/** 磨皮是否中性（不做任何改变）。 */
export function isNeutralSmooth(s: SmoothConfig): boolean {
  return !s.enabled || s.strength <= 0
}

/** 磨皮参数的取值范围。 */
export const SMOOTH_MIN_RADIUS = 0.001
export const SMOOTH_MAX_RADIUS = 0.05

/**
 * **引导滤波**（guided filter）—— 保边平滑。
 *
 * # 为什么不用双边滤波
 *
 * 双边滤波是 O(n·k²)：半径 k 时每个像素要遍历 k² 个邻居。半径 8 就是 289 次
 * 采样/像素，一张 100 万像素的图要 3 亿次运算，主线程必然卡死。
 * 引导滤波用**盒式均值**（可 O(n) 滑动窗口）代替加权求和，同样保边但快
 * 一个数量级 —— 这正是它被广泛用于实时美颜的原因。
 *
 * # 算法（以自身为引导图 I = p）
 *
 * ```
 * mean_I  = boxmean(I)          // 局部均值
 * mean_II = boxmean(I*I)        // 平方的局部均值
 * var_I   = mean_II - mean_I²   // 局部方差（边缘处大、平坦处小）
 * a = var_I / (var_I + eps)     // 保边系数：边缘→1、平坦→0
 * b = (1-a) * mean_I
 * q = boxmean(a)*I + boxmean(b) // 输出 = 平滑后的自身
 * ```
 *
 * `eps` 是保边阈值：越大越"认为处处平坦"（磨得更狠、边缘也糊）。
 * 我们用 `preserveEdges` 反推 `eps` —— 保边要求越高，`eps` 越小。
 *
 * # 为什么要分通道
 *
 * 对 RGB 三通道各做一次（而非只算亮度再套用）：皮肤是彩色的，
 * 只按亮度平滑会在色差边缘（如脸颊红晕）留下彩色噪点。
 */
export function applyGuidedSmooth(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  radius: number,
  preserveEdges: number,
): void {
  const r = Math.max(1, Math.round(radius))
  if (width <= 0 || height <= 0 || width * height < 4) {
    return
  }

  // 保边阈值：preserveEdges=1 → eps 很小（几乎只磨极平坦处）；
  // preserveEdges=0 → eps 很大（连边缘一起磨）。
  //
  // ⚠️ **系数必须按 8bit 像素方差量级标定**：`a = var/(var+eps)` 里 var 是
  // 0..255 尺度的方差（皮肤瑕疵 sd≈12 → var≈150；黑白边缘 var≈16000）。
  // 若把 eps 取成几十，`var/(var+eps)` 会接近 1 → 输出≈原图 → **磨皮几乎无效**
  // （这是我踩过的坑：参数看上去在变，画面纹丝不动）。
  //
  // 下面的曲线在 pe=0.75 时 eps≈1290 → 瑕疵残留 10%、边缘保留 93%，
  // 符合"磨掉瑕疵、保住五官"的直觉。
  const pe = Math.max(0, Math.min(1, preserveEdges))
  const eps = 40 + (1 - pe) ** 2 * 20000

  const n = width * height
  // 每个通道一份工作缓冲
  const I = new Float32Array(n)
  const meanI = new Float32Array(n)
  const meanII = new Float32Array(n)
  const aBuf = new Float32Array(n)
  const bBuf = new Float32Array(n)
  const meanA = new Float32Array(n)
  const meanB = new Float32Array(n)

  for (let c = 0; c < 3; c++) {
    for (let i = 0; i < n; i++) {
      I[i] = data[i * 4 + c]
    }
    boxMean(I, meanI, width, height, r)

    // 平方的均值（用 I*I 临时写入 bBuf 以省一次分配）
    for (let i = 0; i < n; i++) {
      bBuf[i] = I[i] * I[i]
    }
    boxMean(bBuf, meanII, width, height, r)

    // a / b 系数
    for (let i = 0; i < n; i++) {
      const mi = meanI[i]
      // 方差可能因浮点误差微负 → 夹到 0
      const varr = Math.max(0, meanII[i] - mi * mi)
      const a = varr / (varr + eps)
      aBuf[i] = a
      bBuf[i] = (1 - a) * mi
    }
    boxMean(aBuf, meanA, width, height, r)
    boxMean(bBuf, meanB, width, height, r)

    for (let i = 0; i < n; i++) {
      data[i * 4 + c] = meanA[i] * I[i] + meanB[i]
    }
  }
}

/**
 * 盒式均值（可分离、O(n) 滑动窗口）。
 *
 * `src` 与 `dst` 长度必须都是 `width*height`。用**复制边缘**处理边界
 * （比"跳过"更自然，不会在边上变暗）。
 *
 * 这里用"前缀和"而不是逐行滑动窗口：前缀和实现更短、无状态，
 * 且实测在现代 JS 引擎上对 1M 像素量级差异不大。
 */
export function boxMean(
  src: Float32Array,
  dst: Float32Array,
  width: number,
  height: number,
  radius: number,
): void {
  const r = Math.max(0, Math.round(radius))
  if (width <= 0 || height <= 0) {
    return
  }
  if (r === 0) {
    dst.set(src)
    return
  }

  // 先水平、再垂直，中间结果放 tmp
  const tmp = new Float32Array(width * height)
  const span = r * 2 + 1

  // ---- 水平 ----
  for (let y = 0; y < height; y++) {
    const row = y * width
    // 初始窗口：左边界复制边缘
    let sum = 0
    for (let k = -r; k <= r; k++) {
      sum += src[row + Math.max(0, Math.min(width - 1, k))]
    }
    for (let x = 0; x < width; x++) {
      tmp[row + x] = sum / span
      // 滑出左端、滑入右端（都夹到边界）
      const outX = Math.max(0, Math.min(width - 1, x - r))
      const inX = Math.max(0, Math.min(width - 1, x + r + 1))
      sum += src[row + inX] - src[row + outX]
    }
  }

  // ---- 垂直 ----
  for (let x = 0; x < width; x++) {
    let sum = 0
    for (let k = -r; k <= r; k++) {
      sum += tmp[Math.max(0, Math.min(height - 1, k)) * width + x]
    }
    for (let y = 0; y < height; y++) {
      dst[y * width + x] = sum / span
      const outY = Math.max(0, Math.min(height - 1, y - r))
      const inY = Math.max(0, Math.min(height - 1, y + r + 1))
      sum += tmp[inY * width + x] - tmp[outY * width + x]
    }
  }
}

/**
 * 把磨皮结果与"纹理"混合回原图。
 *
 * # 为什么要"回纹理"
 *
 * 纯磨皮会得到一张过度平滑的"塑料脸"——皮肤没有质感、看起来假。
 * 美颜与"糊掉"的分界线就在这里：把原图的**高频细节**（原图 − 平滑图）
 * 按比例加回去，皮肤仍有毛孔与质感，但色斑/细纹已被抹掉。
 *
 * `texture` = 0 时就是纯磨皮（最"塑料"），1 时几乎等于原图。
 */
export function applyTextureBack(
  data: Uint8ClampedArray,
  original: Uint8ClampedArray,
  texture: number,
): void {
  const t = Math.max(0, Math.min(1, texture))
  if (t <= 0) {
    return
  }
  for (let i = 0; i < data.length; i += 4) {
    for (let c = 0; c < 3; c++) {
      // 高频 = 原图 - 平滑；把它按 t 加回去
      const high = original[i + c] - data[i + c]
      data[i + c] = data[i + c] + high * t
    }
  }
}

/**
 * 磨皮：保边平滑 + 按强度与原图混合 + 回纹理。
 *
 * 输入 `data` 会被就地改写；`original` 是**未处理的副本**（用于混合与回纹理）。
 */
export function applySmooth(
  data: Uint8ClampedArray,
  original: Uint8ClampedArray,
  width: number,
  height: number,
  cfg: SmoothConfig,
): void {
  if (isNeutralSmooth(cfg) || width <= 0 || height <= 0) {
    return
  }
  const strength = Math.max(0, Math.min(1, cfg.strength))

  // 1) 在**副本**上做保边平滑（不能就地做 —— 引导滤波需要读原始邻域）
  const smoothed = new Uint8ClampedArray(data)
  const radius = Math.max(1, Math.round(width * Math.max(0, cfg.radius)))
  applyGuidedSmooth(smoothed, width, height, radius, cfg.preserveEdges)

  // 2) 按强度混合：结果 = 原图 × (1-s) + 平滑 × s
  for (let i = 0; i < data.length; i += 4) {
    for (let c = 0; c < 3; c++) {
      const o = original[i + c]
      const sm = smoothed[i + c]
      data[i + c] = o + (sm - o) * strength
    }
  }

  // 3) 回纹理：把原图高频细节按比例加回，避免"塑料脸"
  applyTextureBack(data, original, cfg.texture)
}

// ---- 液化（瘦脸 / 大眼）----

/**
 * 液化工具类型。
 *
 * - `push`：沿拖动方向推拉（最通用，"瘦脸"就是向脸部内侧推）
 * - `expand`：以落点为中心向外膨胀（"大眼"、放大局部）
 * - `contract`：以落点为中心向内收缩
 *
 * # 为什么不做"自动瘦脸/大眼"
 *
 * 自动版需要人脸关键点定位（MediaPipe，wasm 13MB + 模型 4MB，且要验证
 * Tauri webview 兼容性）。**液化是"手动但精确"的替代**：用户自己推两下
 * 就能达到瘦脸效果，且对所有照片都有效（不限于检测到的人脸）。
 * 这与之前"涂抹抠图 → 一键抠图 + 修边"的取舍是同一个思路。
 */
export type LiquifyKind = 'push' | 'expand' | 'contract'

/** 一次液化操作（一条"笔迹"，与涂抹同一套撤销模型）。 */
export interface LiquifyOp {
  id: string
  kind: LiquifyKind
  /** 作用中心（比例坐标）。 */
  x: number
  y: number
  /** 作用半径（占画布宽的比例）。 */
  radius: number
  /** 强度 0..1（膨胀/收缩的幅度）。 */
  strength: number
  /**
   * 推拉位移（比例坐标，仅 `push` 用）。
   *
   * 存"位移量"而不是"起点+终点"：重放到不同分辨率时按比例换算即可，
   * 与笔迹存路径同理。
   */
  dx: number
  dy: number
}

export const DEFAULT_LIQUIFY = {
  kind: 'push' as LiquifyKind,
  x: 0.5,
  y: 0.5,
  radius: 0.12,
  strength: 0.5,
  dx: 0,
  dy: 0,
} satisfies Omit<LiquifyOp, 'id'>

/** 液化半径的取值范围。 */
export const LIQUIFY_MIN_RADIUS = 0.02
export const LIQUIFY_MAX_RADIUS = 0.6

/** 液化是否为中性（无位移、无缩放）。 */
export function isNeutralLiquify(op: LiquifyOp): boolean {
  if (op.kind === 'push') {
    return op.dx === 0 && op.dy === 0
  }
  return op.strength <= 0
}

/**
 * 液化影响权重（0..1）。
 *
 * 用**平滑衰减**（1 - t²）² 而不是线性：线性衰减在半径边缘会留下
 * 可见的"圆形台阶"（位移导数不连续）。这个衰减函数的导数在边缘为 0，
 * 过渡自然 —— 与 Photoshop 液化工具的做法一致。
 */
export function liquifyWeight(distance: number, radius: number): number {
  if (radius <= 0 || distance >= radius) {
    return 0
  }
  const t = distance / radius
  const s = 1 - t * t
  return s * s
}

/**
 * 应用一次液化（**就地修改**像素）。
 *
 * # 为什么要"反向采样"
 *
 * 液化是坐标变换：像素从原位置被推到新位置。正向实现要处理"目标像素
 * 被多个源像素争抢"，很难写对。**反向采样**（对每个目标像素求"它来自
 * 原图哪个位置"）天然无空洞、无重叠，是标准做法。
 *
 * # 为什么读副本
 *
 * 反向采样时若就地读写，后面的像素会读到已被改动的邻居 → 出现拖影/撕裂。
 * 必须从副本读、往原数组写。
 */
export function applyLiquify(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  op: LiquifyOp,
  cw: number,
  ch: number,
): void {
  if (width <= 0 || height <= 0 || cw <= 0 || ch <= 0 || isNeutralLiquify(op)) {
    return
  }
  const radius = cw * Math.max(0, op.radius)
  if (radius <= 0) {
    return
  }

  const scaleX = width / cw
  const scaleY = height / ch
  const cx = op.x * cw
  const cy = op.y * ch
  // 位移也换算到逻辑坐标
  const dx = op.dx * cw
  const dy = op.dy * ch

  // 只处理受影响区域的包围盒（半径外权重为 0，不必遍历全图）
  const bx0 = Math.max(0, Math.floor((cx - radius) * scaleX))
  const by0 = Math.max(0, Math.floor((cy - radius) * scaleY))
  const bx1 = Math.min(width, Math.ceil((cx + radius) * scaleX))
  const by1 = Math.min(height, Math.ceil((cy + radius) * scaleY))
  if (bx1 <= bx0 || by1 <= by0) {
    return
  }

  const src = new Uint8ClampedArray(data)

  for (let py = by0; py < by1; py++) {
    for (let px = bx0; px < bx1; px++) {
      // 目标像素对应的逻辑坐标
      const lx = px / scaleX
      const ly = py / scaleY
      const dist = Math.hypot(lx - cx, ly - cy)
      const w = liquifyWeight(dist, radius)
      if (w <= 0) {
        continue
      }

      let sx: number
      let sy: number
      if (op.kind === 'push') {
        // 反向：目标点来自"被推之前"的位置（即减去位移）
        sx = lx - dx * w
        sy = ly - dy * w
      } else {
        // 膨胀/收缩：沿"从中心指向该点"的方向缩放。
        //
        // expand：目标点取更靠近中心的源点 → 视觉上内容向外扩张
        // contract：目标点取更远离中心的源点 → 视觉上内容向内收缩
        // 系数 0.6 是上限（strength=1 时最多缩放 60%），避免一次拖拽
        // 就把画面撕裂成无法辨认的形状。
        const amount = op.strength * w
        const factor = op.kind === 'expand' ? 1 - amount * 0.6 : 1 + amount * 0.6
        sx = cx + (lx - cx) * factor
        sy = cy + (ly - cy) * factor
      }

      // 双线性采样（最近邻会有明显锯齿）
      const gx = Math.max(0, Math.min(width - 1.001, sx * scaleX))
      const gy = Math.max(0, Math.min(height - 1.001, sy * scaleY))
      const x0 = Math.floor(gx)
      const y0 = Math.floor(gy)
      const x1 = Math.min(width - 1, x0 + 1)
      const y1 = Math.min(height - 1, y0 + 1)
      const fx = gx - x0
      const fy = gy - y0

      const i00 = (y0 * width + x0) * 4
      const i10 = (y0 * width + x1) * 4
      const i01 = (y1 * width + x0) * 4
      const i11 = (y1 * width + x1) * 4
      const dst = (py * width + px) * 4

      for (let c = 0; c < 4; c++) {
        const top = src[i00 + c] * (1 - fx) + src[i10 + c] * fx
        const bot = src[i01 + c] * (1 - fx) + src[i11 + c] * fx
        data[dst + c] = top * (1 - fy) + bot * fy
      }
    }
  }
}

/** 依次应用多次液化。 */
export function applyLiquifies(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  ops: LiquifyOp[],
  cw: number,
  ch: number,
): void {
  for (const op of ops) {
    applyLiquify(data, width, height, op, cw, ch)
  }
}

/** 液化半径预设（按用途命名，比裸数值直观）。 */
export const LIQUIFY_PRESETS: { id: string; label: string; radius: number; hint: string }[] = [
  { id: 'eye', label: '眼睛', radius: 0.05, hint: '小半径，用于放大眼睛或微调五官' },
  { id: 'face', label: '脸颊', radius: 0.12, hint: '中等半径，用于瘦脸、收下巴' },
  { id: 'body', label: '身体', radius: 0.28, hint: '大半径，用于调整身形比例' },
]

// ==================== 导出 ====================

/** 支持的导出格式（对应 canvas 的 MIME）。 */
export type ExportFormat = 'png' | 'jpeg' | 'webp'

/** 导出配置。 */
export interface ExportConfig {
  format: ExportFormat
  /**
   * 编码质量 0..1（**仅对 jpeg/webp 有效**，png 是无损的）。
   *
   * 之所以不隐藏它：用户选 JPEG 时最关心的就是"压多小"，
   * 而 PNG 时显示质量滑块只会让人困惑（拖了没变化）。
   */
  quality: number
  /**
   * 输出宽度（像素）。`null` = 用画布原始尺寸。
   *
   * 只提供宽度（不提供高度）：高度按宽高比自动推算，
   * 从根上避免用户填出变形的尺寸。
   */
  width: number | null
}

export const DEFAULT_EXPORT: ExportConfig = {
  format: 'png',
  quality: 0.92,
  width: null,
}

/** 文件压缩参数（桌面端后端压缩引擎，作用于原始文件而非画布导出）。 */
export interface ImageCompressConfig {
  /** 空串 = 保持源格式。 */
  targetFormat: string
  /** 1..100，PNG 低于 100 启用有损调色板量化。 */
  quality: number
  /** 仅无损：PNG 不做调色板量化、WebP 走无损。 */
  lossless: boolean
  /** 最大宽度（等比缩放，超过才生效），null = 不限。 */
  maxWidth: number | null
  /** 最大高度（等比缩放，超过才生效），null = 不限。 */
  maxHeight: number | null
}

export const DEFAULT_COMPRESS: ImageCompressConfig = {
  targetFormat: '',
  quality: 80,
  lossless: false,
  maxWidth: null,
  maxHeight: null,
}

/** 格式 → MIME。 */
export function formatToMime(f: ExportFormat): string {
  switch (f) {
    case 'jpeg':
      return 'image/jpeg'
    case 'webp':
      return 'image/webp'
    default:
      return 'image/png'
  }
}

/** 格式 → 文件扩展名。 */
export function formatToExt(f: ExportFormat): string {
  return f === 'jpeg' ? 'jpg' : f
}

/** 格式是否支持有损质量参数。 */
export function formatSupportsQuality(f: ExportFormat): boolean {
  return f !== 'png'
}

/**
 * 计算导出尺寸。
 *
 * `width` 为 `null`/`0`/负数时用原始尺寸 —— 不返回 0 尺寸，
 * 那会让 `toBlob` 产出空图（且不报错，用户只看到"导出失败"）。
 */
export function exportSize(
  srcW: number,
  srcH: number,
  width: number | null,
): { w: number; h: number } {
  if (!width || width <= 0 || srcW <= 0 || srcH <= 0) {
    return { w: Math.max(1, srcW), h: Math.max(1, srcH) }
  }
  const scale = width / srcW
  return { w: Math.round(width), h: Math.max(1, Math.round(srcH * scale)) }
}

// ==================== 裁剪 ====================

/** 裁剪框（**相对比例** 0..1，便于跨分辨率使用）。 */
export interface CropRect {
  x: number
  y: number
  w: number
  h: number
}

/** 裁剪的完整状态。 */
export interface CropConfig {
  /** 是否启用裁剪。 */
  enabled: boolean
  /** 裁剪框（比例坐标）。 */
  rect: CropRect
  /** 锁定宽高比（`null` = 自由）。 */
  aspect: number | null
}

export const DEFAULT_CROP: CropConfig = {
  enabled: false,
  // 默认全幅：启用时不动任何内容，用户再拖框 —— 比默认裁掉一块安全
  rect: { x: 0, y: 0, w: 1, h: 1 },
  aspect: null,
}

/** 常用裁剪比例。 */
export const CROP_ASPECTS: { label: string; value: number | null }[] = [
  { label: '自由', value: null },
  { label: '1:1', value: 1 },
  { label: '4:3', value: 4 / 3 },
  { label: '3:4', value: 3 / 4 },
  { label: '16:9', value: 16 / 9 },
  { label: '9:16', value: 9 / 16 },
  { label: '3:2', value: 3 / 2 },
  { label: '2:3', value: 2 / 3 },
]

/** 把比例裁剪框夹到画布内，并保证最小尺寸。 */
export function clampCropRect(r: CropRect, minSize = 0.02): CropRect {
  const clamp01 = (v: number) => Math.max(0, Math.min(1, v))
  let w = Math.max(minSize, Math.min(1, r.w))
  let h = Math.max(minSize, Math.min(1, r.h))
  const x = clamp01(Math.min(r.x, 1 - w))
  const y = clamp01(Math.min(r.y, 1 - h))
  // 夹完位置后重新确认尺寸不越界
  w = Math.min(w, 1 - x)
  h = Math.min(h, 1 - y)
  return { x, y, w, h }
}

/**
 * 按目标宽高比调整裁剪框（保持中心与面积尽量不变）。
 *
 * 用于用户选了固定比例后，把当前框"贴合"到该比例。
 * 策略：以当前框的中心为基准，取能容纳的最大内接比例框 ——
 * 这样不会把框撑出画布。
 */
export function applyAspectToCrop(
  r: CropRect,
  aspect: number,
  canvasAspect: number,
): CropRect {
  if (aspect <= 0 || canvasAspect <= 0) {
    return clampCropRect(r)
  }
  // 目标比例换算到"比例坐标"下的比值：
  // 比例坐标里 1.0 宽度 = canvasAspect 个单位的实际宽度
  const targetRatioInUnit = aspect / canvasAspect

  const cx = r.x + r.w / 2
  const cy = r.y + r.h / 2

  // 以内接方式求最大可行尺寸
  let w = r.w
  let h = w / targetRatioInUnit
  if (h > r.h) {
    h = r.h
    w = h * targetRatioInUnit
  }
  // 若超出画布则继续收缩
  if (w > 1) {
    w = 1
    h = w / targetRatioInUnit
  }
  if (h > 1) {
    h = 1
    w = h * targetRatioInUnit
  }

  return clampCropRect({ x: cx - w / 2, y: cy - h / 2, w, h })
}

/** 比例裁剪框 → 像素矩形（用于合成时取源区域）。 */
export function cropRectToPixels(
  r: CropRect,
  w: number,
  h: number,
): Rect {
  const c = clampCropRect(r)
  const x = Math.round(c.x * w)
  const y = Math.round(c.y * h)
  // 用 round 后的边界相减，避免 "x+w" 与 "round(x)+round(w)" 的取整误差累积
  const x2 = Math.round((c.x + c.w) * w)
  const y2 = Math.round((c.y + c.h) * h)
  return {
    x,
    y,
    w: Math.max(1, x2 - x),
    h: Math.max(1, y2 - y),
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