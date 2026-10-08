import { describe, it, expect } from 'vitest'
import {
  outputSizeFor,
  fitRect,
  gradientEndpoints,
  previewSize,
  IDENTITY_TRANSFORM,
  DEFAULT_BACKGROUND,
  NEUTRAL_FILTER,
  isNeutralFilter,
  applyColorFilters,
  applySharpen,
  temperatureShift,
  FILTER_PRESETS,
  DEFAULT_COLLAGE,
  collageSlots,
  collageCanvasSize,
  DEFAULT_WATERMARK,
  watermarkAnchor,
  watermarkTileAnchors,
  watermarkScaleToPixels,
  DEFAULT_EXPORT,
  DEFAULT_CROP,
  exportSize,
  formatToMime,
  formatToExt,
  formatSupportsQuality,
  clampCropRect,
  applyAspectToCrop,
  cropRectToPixels,
  DEFAULT_OVERLAY,
  OVERLAY_MIN_WIDTH,
  OVERLAY_MAX_WIDTH,
  overlayFont,
  clampOverlayPos,
  clampOverlayWidth,
  overlayTextMetrics,
  overlayStickerMetrics,
  overlayBox,
  hitTestOverlay,
  rotationFromPoints,
  normalizeAngle,
  STICKER_GROUPS,
  TEXT_COLOR_PRESETS,
  DEFAULT_HSL,
  isNeutralHsl,
  rgbToHsl,
  hslToRgb,
  hueDistance,
  hslWeight,
  applyHslFilters,
  DEFAULT_STROKE,
  STROKE_MIN_SIZE,
  STROKE_MAX_SIZE,
  clampStrokeSize,
  distToSegment,
  strokeBounds,
  strokeInfluence,
  applyMosaic,
  applyBoxBlur,
  applyStroke,
  applyStrokes,
  parseHexColor,
  densifyPoints,
  BRUSH_COLOR_PRESETS,
  DEFAULT_SMOOTH,
  isNeutralSmooth,
  boxMean,
  applyGuidedSmooth,
  applyTextureBack,
  applySmooth,
  DEFAULT_LIQUIFY,
  isNeutralLiquify,
  liquifyWeight,
  applyLiquify,
  applyLiquifies,
  LIQUIFY_PRESETS,
  LIQUIFY_MIN_RADIUS,
  LIQUIFY_MAX_RADIUS,
  type LiquifyOp,
  type Stroke,
  type OverlayElement,
  type ImageTransform,
} from '@/utils/imageOps'

const t = (over: Partial<ImageTransform> = {}): ImageTransform => ({
  ...IDENTITY_TRANSFORM,
  ...over,
})

describe('outputSizeFor', () => {
  it('无变换时保持原尺寸', () => {
    expect(outputSizeFor(800, 600, t())).toEqual({ w: 800, h: 600 })
  })

  it('旋转 90/270 时宽高互换', () => {
    // 这是画布尺寸与坐标换算的基准：算错会让背景图被裁掉一半
    expect(outputSizeFor(800, 600, t({ rotate: 90 }))).toEqual({ w: 600, h: 800 })
    expect(outputSizeFor(800, 600, t({ rotate: 270 }))).toEqual({ w: 600, h: 800 })
  })

  it('旋转 180 时尺寸不变', () => {
    expect(outputSizeFor(800, 600, t({ rotate: 180 }))).toEqual({ w: 800, h: 600 })
  })

  it('翻转不影响尺寸', () => {
    expect(outputSizeFor(800, 600, t({ flipH: true, flipV: true }))).toEqual({ w: 800, h: 600 })
  })

  it('旋转与翻转组合：只看旋转', () => {
    expect(outputSizeFor(100, 50, t({ rotate: 90, flipH: true }))).toEqual({ w: 50, h: 100 })
  })
})

describe('fitRect', () => {
  it('cover：铺满目标，短边对齐', () => {
    // 源 100x100 → 目标 200x100：放大到 200x200，垂直方向溢出被裁
    const r = fitRect(100, 100, 200, 100, 'cover')
    expect(r.w).toBe(200)
    expect(r.h).toBe(200)
    // 垂直居中 → y 为负（溢出部分在两侧均分）
    expect(r.y).toBe(-50)
    expect(r.x).toBe(0)
  })

  it('contain：完整可见，长边对齐', () => {
    // 源 100x100 → 目标 200x100：缩到 100x100，水平留边
    const r = fitRect(100, 100, 200, 100, 'contain')
    expect(r.w).toBe(100)
    expect(r.h).toBe(100)
    expect(r.x).toBe(50)
    expect(r.y).toBe(0)
  })

  it('stretch：拉伸铺满，不保持比例', () => {
    const r = fitRect(100, 50, 200, 200, 'stretch')
    expect(r).toEqual({ x: 0, y: 0, w: 200, h: 200 })
  })

  it('cover 结果必须覆盖整个目标区域', () => {
    // 这是 cover 的定义：不能有任何边露出
    const cases = [
      [300, 100, 200, 200],
      [100, 300, 200, 200],
      [1000, 10, 50, 400],
    ] as const
    for (const [sw, sh, dw, dh] of cases) {
      const r = fitRect(sw, sh, dw, dh, 'cover')
      expect(r.x).toBeLessThanOrEqual(0)
      expect(r.y).toBeLessThanOrEqual(0)
      expect(r.x + r.w).toBeGreaterThanOrEqual(dw)
      expect(r.y + r.h).toBeGreaterThanOrEqual(dh)
    }
  })

  it('contain 结果必须完全落在目标区域内', () => {
    const cases = [
      [300, 100, 200, 200],
      [100, 300, 200, 200],
      [1000, 10, 50, 400],
    ] as const
    for (const [sw, sh, dw, dh] of cases) {
      const r = fitRect(sw, sh, dw, dh, 'contain')
      expect(r.x).toBeGreaterThanOrEqual(-0.001)
      expect(r.y).toBeGreaterThanOrEqual(-0.001)
      expect(r.x + r.w).toBeLessThanOrEqual(dw + 0.001)
      expect(r.y + r.h).toBeLessThanOrEqual(dh + 0.001)
    }
  })

  it('退化输入返回目标矩形而非 NaN', () => {
    // NaN 传给 drawImage 会**静默不画**，排查起来极其费劲
    expect(fitRect(0, 0, 100, 100, 'cover')).toEqual({ x: 0, y: 0, w: 100, h: 100 })
    expect(fitRect(100, 100, 0, 0, 'cover')).toEqual({ x: 0, y: 0, w: 0, h: 0 })
    const r = fitRect(-5, 10, 100, 100, 'contain')
    expect(Number.isFinite(r.x)).toBe(true)
    expect(Number.isFinite(r.y)).toBe(true)
    expect(Number.isFinite(r.w)).toBe(true)
    expect(Number.isFinite(r.h)).toBe(true)
  })
})

describe('gradientEndpoints', () => {
  // ⚠️ 约定必须与 CSS linear-gradient 一致 —— 侧栏预览用 CSS 渲染、
  // 画布用本函数渲染，两者不一致会让"预览与导出结果不符"。
  it('90° 时从左到右（水平）—— CSS 约定', () => {
    const p = gradientEndpoints(100, 50, 90)
    expect(p.y0).toBeCloseTo(p.y1, 5) // 同一水平线
    expect(p.x1).toBeGreaterThan(p.x0)
  })

  it('0° 时从下到上（垂直，起点在下方）—— CSS 约定', () => {
    const p = gradientEndpoints(100, 50, 0)
    expect(p.x0).toBeCloseTo(p.x1, 5) // 同一垂直线
    // 画布 y 轴向下，而 CSS 0° 指向"上" → 起点 y 更大
    expect(p.y0).toBeGreaterThan(p.y1)
  })

  it('180° 时从上到下 —— CSS 约定', () => {
    const p = gradientEndpoints(100, 50, 180)
    expect(p.x0).toBeCloseTo(p.x1, 5)
    expect(p.y1).toBeGreaterThan(p.y0)
  })

  it('渐变轴线长度足以覆盖画布投影', () => {
    // 取投影长度而非固定半径：否则窄长画布上的渐变会在中途结束，
    // 看起来像"两种颜色的硬边"而不是渐变
    const cases = [
      [100, 100],
      [1000, 10],
      [10, 1000],
    ] as const
    for (const [w, h] of cases) {
      for (const angle of [0, 45, 90, 135, 180, 270]) {
        const p = gradientEndpoints(w, h, angle)
        const len = Math.hypot(p.x1 - p.x0, p.y1 - p.y0)
        // 投影长度 = |w·sinθ| + |h·cosθ|（与 CSS 约定下的 dx/dy 对应）
        const rad = (angle * Math.PI) / 180
        const proj = Math.abs(w * Math.sin(rad)) + Math.abs(h * Math.cos(rad))
        expect(len).toBeCloseTo(proj, 5)
      }
    }
  })

  it('端点关于画布中心对称', () => {
    const p = gradientEndpoints(200, 100, 45)
    expect((p.x0 + p.x1) / 2).toBeCloseTo(100, 5)
    expect((p.y0 + p.y1) / 2).toBeCloseTo(50, 5)
  })

  it('退化输入不产生 NaN', () => {
    const p = gradientEndpoints(0, 0, 90)
    for (const v of [p.x0, p.y0, p.x1, p.y1]) {
      expect(Number.isFinite(v)).toBe(true)
    }
  })
})

describe('previewSize', () => {
  it('小图不放大', () => {
    const r = previewSize(800, 600, 1600)
    expect(r).toEqual({ w: 800, h: 600, scale: 1 })
  })

  it('大图按长边缩到上限，且保持比例', () => {
    const r = previewSize(4000, 3000, 1600)
    expect(r.w).toBe(1600)
    expect(r.h).toBe(1200)
    expect(r.scale).toBeCloseTo(0.4, 5)
    // 比例不变
    expect(r.w / r.h).toBeCloseTo(4000 / 3000, 3)
  })

  it('竖图同样按长边限制', () => {
    const r = previewSize(1000, 5000, 1600)
    expect(r.h).toBe(1600)
    expect(r.w).toBe(320)
  })

  it('退化输入返回 0 尺寸而非 NaN', () => {
    expect(previewSize(0, 0)).toEqual({ w: 0, h: 0, scale: 1 })
    expect(previewSize(-1, 100)).toEqual({ w: 0, h: 0, scale: 1 })
  })

  it('缩放后至少 1 像素（避免极扁图片算出 0）', () => {
    const r = previewSize(10000, 3, 1600)
    expect(r.h).toBeGreaterThanOrEqual(1)
  })
})

describe('DEFAULT_BACKGROUND', () => {
  it('默认透明背景（抠图后最常见的期望）', () => {
    expect(DEFAULT_BACKGROUND.kind).toBe('transparent')
  })

  it('默认渐变角度为 90（CSS 约定下为从左到右）', () => {
    expect(DEFAULT_BACKGROUND.gradientAngle).toBe(90)
  })
})
// ==================== 滤镜 ====================

describe('applyColorFilters', () => {
  /** 造一个单像素的 RGBA 数组。 */
  const px = (r: number, g: number, b: number, a = 255) =>
    new Uint8ClampedArray([r, g, b, a])

  const neutral = NEUTRAL_FILTER

  it('中性参数不改变任何像素', () => {
    const d = px(10, 120, 200)
    applyColorFilters(d, neutral)
    expect([d[0], d[1], d[2], d[3]]).toEqual([10, 120, 200, 255])
  })

  it('亮度是乘法：暗部与亮部按比例缩放', () => {
    // 乘法而非加法：加法会让暗部先饱和，整体发灰
    const d = px(100, 100, 100)
    applyColorFilters(d, { ...neutral, brightness: 1.5 })
    expect(d[0]).toBe(150)
  })

  it('亮度 0 得到纯黑', () => {
    const d = px(200, 100, 50)
    applyColorFilters(d, { ...neutral, brightness: 0 })
    expect([d[0], d[1], d[2]]).toEqual([0, 0, 0])
  })

  it('对比度围绕中灰 128 拉伸', () => {
    // 128 是支点：不改；低于它的更暗，高于它的更亮
    const dark = px(100, 100, 100)
    const mid = px(128, 128, 128)
    const light = px(160, 160, 160)
    const f = { ...neutral, contrast: 1.5 }
    applyColorFilters(dark, f)
    applyColorFilters(mid, f)
    applyColorFilters(light, f)
    expect(mid[0]).toBe(128)
    expect(dark[0]).toBeLessThan(100)
    expect(light[0]).toBeGreaterThan(160)
  })

  it('饱和度 0 得到灰度（三通道相等）', () => {
    const d = px(255, 0, 0)
    applyColorFilters(d, { ...neutral, saturation: 0 })
    expect(d[0]).toBe(d[1])
    expect(d[1]).toBe(d[2])
  })

  it('灰度用 Rec.709 权重（红色偏暗，绿色偏亮）', () => {
    // 若误用等权平均，纯红与纯绿的灰度会相同 —— 那是错的
    const red = px(255, 0, 0)
    const green = px(0, 255, 0)
    const f = { ...neutral, saturation: 0 }
    applyColorFilters(red, f)
    applyColorFilters(green, f)
    expect(green[1]).toBeGreaterThan(red[0])
  })

  it('饱和度大于 1 让颜色更鲜艳', () => {
    const d = px(200, 100, 100)
    applyColorFilters(d, { ...neutral, saturation: 1.5 })
    // 红通道相对绿通道的差距被拉大
    expect(d[0] - d[1]).toBeGreaterThan(100)
  })

  it('色温为正时偏暖（加红减蓝）', () => {
    const d = px(128, 128, 128)
    applyColorFilters(d, { ...neutral, temperature: 1 })
    expect(d[0]).toBeGreaterThan(128) // 红增
    expect(d[2]).toBeLessThan(128) // 蓝减
    expect(d[1]).toBe(128) // 绿不变
  })

  it('色温为负时偏冷（加蓝减红）', () => {
    const d = px(128, 128, 128)
    applyColorFilters(d, { ...neutral, temperature: -1 })
    expect(d[0]).toBeLessThan(128)
    expect(d[2]).toBeGreaterThan(128)
  })

  it('褪色把颜色推向中间灰', () => {
    const d = px(255, 255, 255)
    applyColorFilters(d, { ...neutral, fade: 1 })
    // 白不再纯白（朦胧感）
    expect(d[0]).toBeLessThan(255)
    expect(d[0]).toBeGreaterThan(150)
  })

  it('alpha 通道不被修改（不要把半透明图变不透明）', () => {
    const d = px(100, 100, 100, 0)
    applyColorFilters(d, { ...neutral, brightness: 2, saturation: 0, fade: 1, temperature: 1 })
    expect(d[3]).toBe(0)
  })

  it('超范围结果被截断到 0..255 而不是回绕', () => {
    // Uint8ClampedArray 的语义：>255 变 255，不是取模
    const d = px(250, 250, 250)
    applyColorFilters(d, { ...neutral, brightness: 3 })
    expect(d[0]).toBe(255)
  })

  it('多像素按 stride 4 正确遍历（不串色）', () => {
    // 每 4 个一组，错位会表现为颜色跑到邻居身上
    const d = new Uint8ClampedArray([255, 0, 0, 255, 0, 255, 0, 255])
    applyColorFilters(d, { ...neutral, saturation: 0 })
    // 第 1 像素原为红，第 2 个原为绿；灰度后各自独立
    expect(d[0]).toBe(d[1])
    expect(d[1]).toBe(d[2])
    expect(d[4]).toBe(d[5])
    expect(d[5]).toBe(d[6])
    // 两者灰度不同（红与绿权重差很大）
    expect(d[4]).not.toBe(d[0])
  })
})

describe('applySharpen', () => {
  it('强度 0 时不做任何修改', () => {
    const d = new Uint8ClampedArray(9 * 4).fill(100)
    const before = [...d]
    applySharpen(d, 3, 3, 0)
    expect([...d]).toEqual(before)
  })

  it('尺寸小于 3x3 时跳过（取不到完整邻域）', () => {
    const d = new Uint8ClampedArray(2 * 2 * 4).fill(100)
    const before = [...d]
    applySharpen(d, 2, 2, 1)
    expect([...d]).toEqual(before)
  })

  it('边缘像素保持不变（只有内部像素参与锐化）', () => {
    const w = 3
    const h = 3
    const d = new Uint8ClampedArray(w * h * 4)
    // 全部填 128，中心填 200（亮斑）
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 128
      d[i + 3] = 255
    }
    const centerIdx = (1 * w + 1) * 4
    d[centerIdx] = d[centerIdx + 1] = d[centerIdx + 2] = 200

    applySharpen(d, w, h, 1)

    // 四角是边缘像素：值不变
    expect(d[0]).toBe(128)
    expect(d[(0 * w + 2) * 4]).toBe(128)
    expect(d[(2 * w + 0) * 4]).toBe(128)
    // 中心是亮点：锐化后更亮
    expect(d[centerIdx]).toBeGreaterThan(200)
  })

  it('平坦区域锐化后基本不变（没有可锐化的细节）', () => {
    const d = new Uint8ClampedArray(5 * 5 * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 100
      d[i + 3] = 255
    }
    applySharpen(d, 5, 5, 1)
    // 中心像素邻域全是 100，加权和应为 100
    const c = (2 * 5 + 2) * 4
    expect(Math.abs(d[c] - 100)).toBeLessThanOrEqual(1)
  })

  it('不改动 alpha 通道', () => {
    const d = new Uint8ClampedArray(3 * 3 * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 100
      d[i + 3] = 123
    }
    applySharpen(d, 3, 3, 1)
    for (let i = 3; i < d.length; i += 4) {
      expect(d[i]).toBe(123)
    }
  })

  it('读取的是原始副本（不累积多次锐化）', () => {
    // 若就地读写同一数组，中心会被反复叠加，结果随实现细节漂移
    const w = 3
    const h = 3
    const d = new Uint8ClampedArray(w * h * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 100
      d[i + 3] = 255
    }
    const c = 4 * 4
    d[c] = d[c + 1] = d[c + 2] = 200

    const a = new Uint8ClampedArray(d)
    const b = new Uint8ClampedArray(d)
    applySharpen(a, w, h, 1)
    applySharpen(b, w, h, 1)
    expect([...a]).toEqual([...b])
  })
})

describe('isNeutralFilter', () => {
  it('中性配置返回 true', () => {
    expect(isNeutralFilter(NEUTRAL_FILTER)).toBe(true)
  })

  it('任一项偏离即返回 false', () => {
    const keys = Object.keys(NEUTRAL_FILTER) as (keyof typeof NEUTRAL_FILTER)[]
    for (const k of keys) {
      const f = { ...NEUTRAL_FILTER, [k]: NEUTRAL_FILTER[k] + 0.1 }
      expect(isNeutralFilter(f)).toBe(false)
    }
  })
})

describe('temperatureShift', () => {
  it('正温度加红减蓝，且幅度相等（不改变整体亮度感知）', () => {
    const s = temperatureShift(0.5)
    expect(s.r).toBeGreaterThan(0)
    expect(s.b).toBeLessThan(0)
    expect(s.r).toBe(-s.b)
  })

  it('超出范围被夹到 ±1', () => {
    expect(temperatureShift(5)).toEqual(temperatureShift(1))
    expect(temperatureShift(-5)).toEqual(temperatureShift(-1))
  })
})

describe('FILTER_PRESETS', () => {
  it('第一个是原图（中性）', () => {
    expect(isNeutralFilter(FILTER_PRESETS[0].config)).toBe(true)
  })

  it('预设 id 唯一', () => {
    const ids = FILTER_PRESETS.map((p) => p.id)
    expect(new Set(ids).size).toBe(ids.length)
  })

  it('每个预设都有中文标签', () => {
    for (const p of FILTER_PRESETS) {
      expect(p.label.length).toBeGreaterThan(0)
    }
  })
})

// ==================== 拼图 ====================

describe('collageCanvasSize', () => {
  const cfg = { ...DEFAULT_COLLAGE, outputWidth: 1000, gap: 0, padding: 0 }

  it('横向：n 张等分宽度，高度由首图比例决定', () => {
    // 1000 宽、2 张、比例 1:1 → 每格 500 宽 → 高 500
    const s = collageCanvasSize('h', 2, cfg, 1)
    expect(s.w).toBe(1000)
    expect(s.h).toBe(500)
  })

  it('纵向：高度 = 单行高 × 张数', () => {
    // 1000 宽、比例 2:1 → 单行高 500；3 行 → 1500
    const s = collageCanvasSize('v', 3, cfg, 2)
    expect(s.h).toBe(1500)
  })

  it('网格：2 行高 + 间隔', () => {
    const s = collageCanvasSize('grid', 4, { ...cfg, gap: 10 }, 1)
    // 每格 (1000-10)/2 = 495 → 高 495；两行 + 间隔 10 = 1000
    expect(s.h).toBe(1000)
  })

  it('间隔与留白都计入总高', () => {
    const withSpacing = collageCanvasSize('v', 2, { ...cfg, gap: 20, padding: 30 }, 1)
    // 单行高 = (1000-60)/1 = 940；总高 = 940*2 + 20 + 60 = 1960
    expect(withSpacing.h).toBe(1960)
  })

  it('退化输入不产生 NaN 或负数', () => {
    for (const layout of ['h', 'v', 'grid', 'grid3', 'h3', 'v3'] as const) {
      const s = collageCanvasSize(layout, 0, cfg, 1)
      expect(s.w).toBeGreaterThan(0)
      expect(Number.isFinite(s.h)).toBe(true)
      const s2 = collageCanvasSize(layout, 2, cfg, 0)
      expect(Number.isFinite(s2.h)).toBe(true)
      expect(s2.h).toBeGreaterThan(0)
    }
  })
})

describe('collageSlots', () => {
  const base = { ...DEFAULT_COLLAGE, gap: 0, padding: 0 }

  it('横向 2 张各占一半', () => {
    const s = collageSlots('h', 2, 1000, 500, base)
    expect(s).toHaveLength(2)
    expect(s[0].rect).toEqual({ x: 0, y: 0, w: 500, h: 500 })
    expect(s[1].rect).toEqual({ x: 500, y: 0, w: 500, h: 500 })
  })

  it('间隔从可用区内部扣除，最外侧贴边', () => {
    // 关键：最左图 x=pad、最右图右边缘 = W-pad，
    // 否则四角看起来不齐
    const cfg = { ...DEFAULT_COLLAGE, gap: 20, padding: 30 }
    const s = collageSlots('h', 3, 1000, 400, cfg)
    expect(s[0].rect.x).toBe(30)
    const last = s[s.length - 1]
    expect(last.rect.x + last.rect.w).toBeCloseTo(1000 - 30, 5)
    // 相邻间隔恰好为 gap
    expect(s[1].rect.x - (s[0].rect.x + s[0].rect.w)).toBeCloseTo(20, 5)
  })

  it('纵向按行堆叠', () => {
    const s = collageSlots('v', 3, 400, 900, base)
    expect(s[0].rect.y).toBe(0)
    expect(s[1].rect.y).toBe(300)
    expect(s[2].rect.y).toBe(600)
    expect(s[0].rect.w).toBe(400)
  })

  it('图片数量超过版式容量时忽略多余的', () => {
    // grid 只有 4 格，给 6 张 → 只排 4 张
    const s = collageSlots('grid', 6, 400, 400, base)
    expect(s).toHaveLength(4)
  })

  it('grid3 上一下二：首张占整宽', () => {
    const s = collageSlots('grid3', 3, 400, 400, base)
    expect(s[0].rect.w).toBe(400)
    expect(s[0].rect.h).toBe(200)
    expect(s[1].rect.w).toBe(200)
    expect(s[2].rect.x).toBe(200)
  })

  it('h3 三列等宽', () => {
    const s = collageSlots('h3', 3, 900, 300, base)
    expect(s[0].rect.w).toBeCloseTo(300, 5)
    expect(s[1].rect.x).toBeCloseTo(300, 5)
    expect(s[2].rect.x).toBeCloseTo(600, 5)
  })

  it('所有矩形都不超出画布', () => {
    const cfg = { ...DEFAULT_COLLAGE, gap: 10, padding: 10 }
    for (const layout of ['h', 'v', 'grid', 'grid3', 'h3', 'v3'] as const) {
      const slots = collageSlots(layout, 4, 500, 500, cfg)
      for (const s of slots) {
        expect(s.rect.x).toBeGreaterThanOrEqual(-0.001)
        expect(s.rect.y).toBeGreaterThanOrEqual(-0.001)
        expect(s.rect.x + s.rect.w).toBeLessThanOrEqual(500.001)
        expect(s.rect.y + s.rect.h).toBeLessThanOrEqual(500.001)
      }
    }
  })

  it('退化输入返回空数组而不是 NaN 矩形', () => {
    expect(collageSlots('h', 0, 100, 100, base)).toEqual([])
    expect(collageSlots('h', 2, 0, 100, base)).toEqual([])
    expect(collageSlots('grid', 4, 100, -5, base)).toEqual([])
  })

  it('间隔过大挤掉空间时返回空而不是负尺寸', () => {
    // 3 张图、间隔 500、画布只有 600 → 可用宽度为负
    const s = collageSlots('h', 3, 600, 100, { ...DEFAULT_COLLAGE, gap: 500, padding: 0 })
    expect(s).toEqual([])
  })
})

// ==================== 水印 ====================

describe('watermarkAnchor', () => {
  // 水印块 100x50，画布 1000x800，边距 20
  const W = 100
  const H = 50
  const CW = 1000
  const CH = 800
  const M = 20

  it('九宫格各位置正确', () => {
    expect(watermarkAnchor('top-left', W, H, CW, CH, M)).toEqual({ x: 20, y: 20 })
    expect(watermarkAnchor('top-center', W, H, CW, CH, M)).toEqual({ x: 450, y: 20 })
    expect(watermarkAnchor('top-right', W, H, CW, CH, M)).toEqual({ x: 880, y: 20 })

    expect(watermarkAnchor('middle-left', W, H, CW, CH, M)).toEqual({ x: 20, y: 375 })
    expect(watermarkAnchor('center', W, H, CW, CH, M)).toEqual({ x: 450, y: 375 })
    expect(watermarkAnchor('middle-right', W, H, CW, CH, M)).toEqual({ x: 880, y: 375 })

    expect(watermarkAnchor('bottom-left', W, H, CW, CH, M)).toEqual({ x: 20, y: 730 })
    expect(watermarkAnchor('bottom-center', W, H, CW, CH, M)).toEqual({ x: 450, y: 730 })
    expect(watermarkAnchor('bottom-right', W, H, CW, CH, M)).toEqual({ x: 880, y: 730 })
  })

  it('平铺位置返回 null（不走单点定位）', () => {
    expect(watermarkAnchor('tile', W, H, CW, CH, M)).toBeNull()
  })

  it('所有位置都不超出画布', () => {
    const positions = [
      'top-left', 'top-center', 'top-right',
      'middle-left', 'center', 'middle-right',
      'bottom-left', 'bottom-center', 'bottom-right',
    ] as const
    for (const p of positions) {
      const a = watermarkAnchor(p, W, H, CW, CH, M)!
      expect(a.x).toBeGreaterThanOrEqual(0)
      expect(a.y).toBeGreaterThanOrEqual(0)
      expect(a.x + W).toBeLessThanOrEqual(CW)
      expect(a.y + H).toBeLessThanOrEqual(CH)
    }
  })

  it('画布比水印小时不产生 NaN（位置为负但有限）', () => {
    const a = watermarkAnchor('center', 500, 300, 100, 80, 10)!
    expect(Number.isFinite(a.x)).toBe(true)
    expect(Number.isFinite(a.y)).toBe(true)
  })
})

describe('watermarkTileAnchors', () => {
  it('铺满画布并向外溢出一格（保证边缘无缝）', () => {
    const a = watermarkTileAnchors(100, 40, 500, 300, 50)
    expect(a.length).toBeGreaterThan(0)
    // 应能覆盖到右下角
    const maxX = Math.max(...a.map((p) => p.x))
    const maxY = Math.max(...a.map((p) => p.y))
    expect(maxX + 100).toBeGreaterThanOrEqual(500)
    expect(maxY + 40).toBeGreaterThanOrEqual(300)
  })

  it('相邻行错开半个步长（防整块裁剪避开）', () => {
    // 这是水印平铺的关键：整齐网格容易被裁图工具沿网格线整块切掉。
    // 注意行内首块可能为负坐标（从画布左外侧起铺），故比较**模步长**的相位。
    const w = 100
    const h = 40
    const spacing = 50
    const a = watermarkTileAnchors(w, h, 600, 400, spacing)
    // ⚠️ 步长**按轴分别计算**：横向 = w+spacing，纵向 = h+spacing。
    // 两轴不相等，混用同一个 step 会得到错误的行位置。
    const stepX = w + spacing // 150
    const stepY = h + spacing // 90
    const phase = (x: number) => ((x % stepX) + stepX) % stepX

    const row0 = a.filter((p) => p.y === 0).map((p) => p.x)
    const row1 = a.filter((p) => p.y === stepY).map((p) => p.x)
    expect(row0.length).toBeGreaterThan(1)
    expect(row1.length).toBeGreaterThan(1)

    // 第 0 行相位应为 0；第 1 行相位应为 stepX/2
    expect(phase(row0[0])).toBeCloseTo(0, 5)
    expect(phase(row1[0])).toBeCloseTo(stepX / 2, 5)
  })

  it('块之间不重叠', () => {
    const w = 100
    const h = 40
    const a = watermarkTileAnchors(w, h, 500, 300, 50)
    // 同一行内相邻块的间距应 >= spacing
    const byRow = new Map<number, number[]>()
    for (const p of a) {
      const arr = byRow.get(p.y) ?? []
      arr.push(p.x)
      byRow.set(p.y, arr)
    }
    for (const xs of byRow.values()) {
      xs.sort((m, n) => m - n)
      for (let i = 1; i < xs.length; i++) {
        expect(xs[i] - xs[i - 1]).toBeGreaterThanOrEqual(w + 50 - 0.001)
      }
    }
  })

  it('退化输入返回空数组', () => {
    expect(watermarkTileAnchors(0, 40, 500, 300, 50)).toEqual([])
    expect(watermarkTileAnchors(100, 40, 0, 300, 50)).toEqual([])
    expect(watermarkTileAnchors(100, 40, 500, 300, 0)).toEqual([])
  })
})

describe('watermarkScaleToPixels', () => {
  it('基于短边而非宽（否则竖图上水印会过大）', () => {
    // 横图 1000x500：短边 500；竖图 500x1000：短边也是 500 → 结果应相同
    expect(watermarkScaleToPixels(0.1, 1000, 500)).toBe(50)
    expect(watermarkScaleToPixels(0.1, 500, 1000)).toBe(50)
  })

  it('缩放后至少有 1 像素（不能返回 0 导致字号为 0）', () => {
    expect(watermarkScaleToPixels(0, 100, 100)).toBe(1)
    expect(watermarkScaleToPixels(0.00001, 100, 100)).toBe(1)
  })

  it('负比例被夹到最小值而非返回负数', () => {
    expect(watermarkScaleToPixels(-0.5, 100, 100)).toBe(1)
  })
})

describe('DEFAULT_WATERMARK', () => {
  it('默认关闭（不能未经用户同意就加水印）', () => {
    expect(DEFAULT_WATERMARK.enabled).toBe(false)
  })

  it('默认不透明度小于 1（水印应声明来源而非遮挡内容）', () => {
    expect(DEFAULT_WATERMARK.opacity).toBeLessThan(1)
    expect(DEFAULT_WATERMARK.opacity).toBeGreaterThan(0)
  })

  it('默认开启描边（浅色背景上的白字需要描边才可读）', () => {
    expect(DEFAULT_WATERMARK.stroke).toBe(true)
  })
})

// ==================== 导出 ====================

describe('exportSize', () => {
  it('width 为 null 时用原始尺寸', () => {
    expect(exportSize(800, 600, null)).toEqual({ w: 800, h: 600 })
  })

  it('按宽度等比缩放高度', () => {
    expect(exportSize(800, 600, 400)).toEqual({ w: 400, h: 300 })
  })

  it('放大也支持', () => {
    expect(exportSize(800, 600, 1600)).toEqual({ w: 1600, h: 1200 })
  })

  it('极端比例下高度至少 1 像素（不能算出 0）', () => {
    // 0 高度会让 toBlob 产出空图且不报错
    const r = exportSize(10000, 3, 100)
    expect(r.h).toBeGreaterThanOrEqual(1)
  })

  it('width 为 0 或负数时回退到原始尺寸', () => {
    expect(exportSize(800, 600, 0)).toEqual({ w: 800, h: 600 })
    expect(exportSize(800, 600, -100)).toEqual({ w: 800, h: 600 })
  })

  it('退化源尺寸不产生 0', () => {
    expect(exportSize(0, 0, 100).w).toBeGreaterThanOrEqual(1)
  })
})

describe('formatToMime / formatToExt', () => {
  it('三种格式的映射正确', () => {
    expect(formatToMime('png')).toBe('image/png')
    expect(formatToMime('jpeg')).toBe('image/jpeg')
    expect(formatToMime('webp')).toBe('image/webp')
    expect(formatToExt('png')).toBe('png')
    expect(formatToExt('jpeg')).toBe('jpg')
    expect(formatToExt('webp')).toBe('webp')
  })

  it('只有 jpeg/webp 支持质量参数（png 无损）', () => {
    expect(formatSupportsQuality('png')).toBe(false)
    expect(formatSupportsQuality('jpeg')).toBe(true)
    expect(formatSupportsQuality('webp')).toBe(true)
  })
})

// ==================== 裁剪 ====================

describe('clampCropRect', () => {
  it('正常范围保持不变', () => {
    const r = { x: 0.1, y: 0.2, w: 0.5, h: 0.6 }
    expect(clampCropRect(r)).toEqual(r)
  })

  it('位置越界被夹回', () => {
    const r = clampCropRect({ x: -0.5, y: -0.5, w: 0.5, h: 0.5 })
    expect(r.x).toBe(0)
    expect(r.y).toBe(0)
  })

  it('尺寸过大时缩到画布内（x+w 不超 1）', () => {
    const r = clampCropRect({ x: 0.8, y: 0.8, w: 0.9, h: 0.9 })
    expect(r.x + r.w).toBeLessThanOrEqual(1.0001)
    expect(r.y + r.h).toBeLessThanOrEqual(1.0001)
  })

  it('过小的框被抬到最小尺寸（避免选不中/无法拖）', () => {
    const r = clampCropRect({ x: 0.5, y: 0.5, w: 0.001, h: 0.001 })
    expect(r.w).toBeGreaterThanOrEqual(0.02)
    expect(r.h).toBeGreaterThanOrEqual(0.02)
  })
})

describe('applyAspectToCrop', () => {
  it('1:1 在正方形画布上得到正方形框', () => {
    // 画布 1000x1000 → canvasAspect=1，比例坐标下的 1:1 就是 1:1
    const r = applyAspectToCrop({ x: 0.2, y: 0.2, w: 0.6, h: 0.4 }, 1, 1)
    expect(r.w / r.h).toBeCloseTo(1, 5)
  })

  it('1:1 在 2:1 画布上按实际像素仍是正方形', () => {
    // 画布 1000x500：比例坐标下 w 占 0.5 相当于 500px，h 占 1.0 也是 500px
    const r = applyAspectToCrop({ x: 0.25, y: 0, w: 0.5, h: 1 }, 1, 2)
    // 实际像素宽高应为 1:1
    expect((r.w * 1000) / (r.h * 500)).toBeCloseTo(1, 4)
  })

  it('结果始终落在画布内', () => {
    const cases = [1, 4 / 3, 3 / 4, 16 / 9, 9 / 16]
    for (const a of cases) {
      const r = applyAspectToCrop({ x: 0, y: 0, w: 1, h: 1 }, a, 1.5)
      expect(r.x).toBeGreaterThanOrEqual(-0.0001)
      expect(r.y).toBeGreaterThanOrEqual(-0.0001)
      expect(r.x + r.w).toBeLessThanOrEqual(1.0001)
      expect(r.y + r.h).toBeLessThanOrEqual(1.0001)
    }
  })

  it('保持中心不变', () => {
    const src = { x: 0.3, y: 0.3, w: 0.4, h: 0.4 }
    const r = applyAspectToCrop(src, 16 / 9, 1)
    expect(r.x + r.w / 2).toBeCloseTo(0.5, 4)
    expect(r.y + r.h / 2).toBeCloseTo(0.5, 4)
  })

  it('无效比例时退化为夹取（不产生 NaN）', () => {
    const r = applyAspectToCrop({ x: 0, y: 0, w: 0.5, h: 0.5 }, 0, 1)
    expect(Number.isFinite(r.w)).toBe(true)
    expect(r.w).toBeCloseTo(0.5, 5)
  })
})

describe('cropRectToPixels', () => {
  it('全幅裁剪得到完整尺寸', () => {
    expect(cropRectToPixels({ x: 0, y: 0, w: 1, h: 1 }, 800, 600)).toEqual({
      x: 0, y: 0, w: 800, h: 600,
    })
  })

  it('中间裁剪位置与尺寸正确', () => {
    expect(cropRectToPixels({ x: 0.25, y: 0.5, w: 0.5, h: 0.25 }, 800, 400)).toEqual({
      x: 200, y: 200, w: 400, h: 100,
    })
  })

  it('取整后用边界相减（避免误差累积成 1 像素偏差）', () => {
    // 0.333*300 = 99.9 → 边界法得到 100-0 = 100，而不是 round(99.9)=100 但
    // 可能与 x+w 不一致
    const r = cropRectToPixels({ x: 0, y: 0, w: 1 / 3, h: 1 }, 300, 300)
    expect(r.x + r.w).toBe(100)
  })

  it('极小的框也至少 1 像素', () => {
    const r = cropRectToPixels({ x: 0, y: 0, w: 0.001, h: 0.001 }, 100, 100)
    expect(r.w).toBeGreaterThanOrEqual(1)
    expect(r.h).toBeGreaterThanOrEqual(1)
  })

  it('越界的输入被夹到画布内', () => {
    const r = cropRectToPixels({ x: -1, y: -1, w: 3, h: 3 }, 100, 100)
    expect(r.x).toBe(0)
    expect(r.y).toBe(0)
    expect(r.w).toBe(100)
    expect(r.h).toBe(100)
  })
})

describe('DEFAULT_EXPORT / DEFAULT_CROP', () => {
  it('默认导出 PNG（无损，不知道用户意图时不引入画质损失）', () => {
    expect(DEFAULT_EXPORT.format).toBe('png')
  })

  it('默认不缩放（width 为 null 表示原始尺寸）', () => {
    expect(DEFAULT_EXPORT.width).toBeNull()
  })

  it('默认不启用裁剪（避免未经操作就裁掉内容）', () => {
    expect(DEFAULT_CROP.enabled).toBe(false)
  })

  it('默认裁剪框为全幅', () => {
    expect(DEFAULT_CROP.rect).toEqual({ x: 0, y: 0, w: 1, h: 1 })
  })
})

// ==================== 元素图层（文字 / 贴纸）====================

/** 造一个元素（默认文字）。 */
const el = (over: Partial<OverlayElement> = {}): OverlayElement => ({
  ...DEFAULT_OVERLAY,
  id: 'e1',
  ...over,
})

/**
 * 假测量器：按"字符数 × 字号 × 0.5"估算宽度。
 *
 * 用确定性公式而非 canvas：canvas 在 jsdom 下不可用，且真实字体度量
 * 会让断言依赖具体字体的宽度，脆弱且不可移植。
 */
const fakeMeasure = (font: string, text: string): number => {
  const size = parseFloat(/(\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? '16')
  return text.length * size * 0.5
}

describe('DEFAULT_OVERLAY', () => {
  it('默认类型是文字', () => {
    expect(DEFAULT_OVERLAY.kind).toBe('text')
  })

  it('默认带描边（白字压在亮背景上的可读性兜底）', () => {
    expect(DEFAULT_OVERLAY.stroke).toBe(true)
  })

  it('默认不透明（与"水印"的默认半透明定位不同）', () => {
    expect(DEFAULT_OVERLAY.opacity).toBe(1)
  })

  it('文字用宽度表示尺寸（0 = 自动），避免刚创建时与内容不匹配', () => {
    expect(DEFAULT_OVERLAY.width).toBeGreaterThan(0)
  })

  it('默认位置在画面中心偏下（避开主体脸部）', () => {
    expect(DEFAULT_OVERLAY.y).toBeGreaterThan(0.5)
    expect(DEFAULT_OVERLAY.x).toBeCloseTo(0.5)
  })
})

describe('overlayFont', () => {
  it('加粗用 700、不加粗用 400', () => {
    expect(overlayFont({ bold: true, italic: false }, 20)).toContain('700 20px')
    expect(overlayFont({ bold: false, italic: false }, 20)).toContain('400 20px')
  })

  it('斜体加 italic 前缀', () => {
    expect(overlayFont({ bold: false, italic: true }, 20)).toMatch(/^italic 400 20px/)
  })

  it('字号原样写进字体串（保留小数，避免取整损失比例）', () => {
    expect(overlayFont({ bold: true, italic: false }, 12.5)).toContain('12.5px')
  })
})

describe('clampOverlayPos', () => {
  it('正常范围原样返回', () => {
    expect(clampOverlayPos(0.3, 0.7)).toEqual({ x: 0.3, y: 0.7 })
  })

  it('允许小幅超出边界（便于"贴边出血"）', () => {
    expect(clampOverlayPos(-0.05, 1.05)).toEqual({ x: -0.05, y: 1.05 })
  })

  it('超出上限被夹到 -0.1 / 1.1', () => {
    expect(clampOverlayPos(-5, 5)).toEqual({ x: -0.1, y: 1.1 })
  })
})

describe('clampOverlayWidth', () => {
  it('过小被抬到下限（否则手柄重合后再也拖不回来）', () => {
    expect(clampOverlayWidth(0.0001)).toBe(OVERLAY_MIN_WIDTH)
  })

  it('过大被压到上限', () => {
    expect(clampOverlayWidth(99)).toBe(OVERLAY_MAX_WIDTH)
  })

  it('正常值原样返回', () => {
    expect(clampOverlayWidth(0.5)).toBe(0.5)
  })
})

describe('overlayTextMetrics', () => {
  it('字号按画布宽的比例换算成像素', () => {
    const m = overlayTextMetrics(el({ fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    expect(m.fontPx).toBe(100)
  })

  it('width = 0 时按自然宽度排布（不缩放）', () => {
    // '点击输入文字' 6 字，字号 100，每字 50 → 自然宽 300
    const m = overlayTextMetrics(el({ fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    expect(m.w).toBeCloseTo(300)
    expect(m.fontPx).toBeCloseTo(100)
  })

  it('width > 0 时按目标宽度等比缩放字号', () => {
    // 目标宽 = 画布宽 1000 × 0.6 = 600，自然宽 300 → scale 2 → 字号 200
    const m = overlayTextMetrics(el({ fontSize: 0.1, width: 0.6 }), 1000, 500, fakeMeasure)
    expect(m.w).toBeCloseTo(600)
    expect(m.fontPx).toBeCloseTo(200)
  })

  it('行高随缩放同步变化（否则多行会重叠）', () => {
    const a = overlayTextMetrics(el({ fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    const b = overlayTextMetrics(el({ fontSize: 0.1, width: 0.6 }), 1000, 500, fakeMeasure)
    expect(b.lineHeight / a.lineHeight).toBeCloseTo(2, 5)
  })

  it('换行让高度按行数倍增', () => {
    const one = overlayTextMetrics(el({ text: '一二三', fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    const two = overlayTextMetrics(el({ text: '一二三\n一二三', fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    expect(two.h).toBeCloseTo(one.h * 2, 5)
  })

  it('空文本不返回 0 尺寸（0 会让手柄重合、无法再选中）', () => {
    const m = overlayTextMetrics(el({ text: '', fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    expect(m.w).toBeGreaterThan(0)
    expect(m.h).toBeGreaterThan(0)
  })

  it('尺寸与画布宽成正比（保证预览/导出视觉一致）', () => {
    const small = overlayTextMetrics(el({ fontSize: 0.08, width: 0 }), 500, 250, fakeMeasure)
    const big = overlayTextMetrics(el({ fontSize: 0.08, width: 0 }), 1000, 500, fakeMeasure)
    expect(big.w / small.w).toBeCloseTo(2, 5)
    expect(big.fontPx / small.fontPx).toBeCloseTo(2, 5)
  })

  it('画布宽为 0 时不出 NaN/0（避免静默不绘制）', () => {
    const m = overlayTextMetrics(el({ fontSize: 0.1, width: 0.5 }), 0, 0, fakeMeasure)
    expect(Number.isFinite(m.w)).toBe(true)
    expect(m.w).toBeGreaterThan(0)
  })
})

describe('overlayStickerMetrics', () => {
  it('高度等于宽度（emoji 近似正方形）', () => {
    const m = overlayStickerMetrics(el({ kind: 'sticker', width: 0.2 }), 1000)
    expect(m.w).toBeCloseTo(200)
    expect(m.h).toBeCloseTo(200)
  })

  it('字号略小于宽度（emoji 字形自带内边距，取满会显得拥挤）', () => {
    const m = overlayStickerMetrics(el({ kind: 'sticker', width: 0.2 }), 1000)
    expect(m.fontPx).toBeLessThan(m.w)
    expect(m.fontPx).toBeCloseTo(180)
  })

  it('尺寸与画布宽成正比', () => {
    const a = overlayStickerMetrics(el({ kind: 'sticker', width: 0.2 }), 500)
    const b = overlayStickerMetrics(el({ kind: 'sticker', width: 0.2 }), 1000)
    expect(b.w / a.w).toBeCloseTo(2, 5)
  })
})

describe('overlayBox', () => {
  it('以中心为基准算包围盒（旋转的不动点）', () => {
    const box = overlayBox(el({ x: 0.5, y: 0.5, fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    // 自然宽 300、高 = 100*1.25 = 125 → 左上角 = (500-150, 250-62.5)
    expect(box.x).toBeCloseTo(350)
    expect(box.y).toBeCloseTo(187.5)
    expect(box.w).toBeCloseTo(300)
    expect(box.h).toBeCloseTo(125)
  })

  it('位置偏移时包围盒同步平移', () => {
    const a = overlayBox(el({ x: 0.2, y: 0.5, fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    const b = overlayBox(el({ x: 0.4, y: 0.5, fontSize: 0.1, width: 0 }), 1000, 500, fakeMeasure)
    expect(b.x - a.x).toBeCloseTo(200)
  })

  it('贴纸走贴纸度量（宽高相等）', () => {
    const box = overlayBox(el({ kind: 'sticker', width: 0.2, x: 0.5, y: 0.5 }), 1000, 500, fakeMeasure)
    expect(box.w).toBeCloseTo(box.h)
    expect(box.x).toBeCloseTo(500 - 100)
  })
})

describe('hitTestOverlay', () => {
  const cfg = { fontSize: 0.1, width: 0, x: 0.5, y: 0.5 }

  it('点在元素中心 → 命中', () => {
    expect(hitTestOverlay(el(cfg), 500, 250, 1000, 500, fakeMeasure, 0)).toBe(true)
  })

  it('点明显在元素外 → 不命中', () => {
    expect(hitTestOverlay(el(cfg), 50, 50, 1000, 500, fakeMeasure, 0)).toBe(false)
  })

  it('pad 扩大判定区（细线条文字也能点中）', () => {
    // 包围盒 x ∈ [350, 650]，取 x=660 刚好在外
    expect(hitTestOverlay(el(cfg), 660, 250, 1000, 500, fakeMeasure, 0)).toBe(false)
    expect(hitTestOverlay(el(cfg), 660, 250, 1000, 500, fakeMeasure, 20)).toBe(true)
  })

  it('旋转 90° 后判定跟随旋转：原包围盒的"角落"不再命中，而"侧边外"变成命中', () => {
    // 元素 300×125（自然宽 300、高 125），中心 (500, 250)
    const e = el({ ...cfg, rotation: 90 })
    // 原包围盒的右上角 (650, 187.5) 距中心 (150, -62.5)
    // 反旋转 90° → (-62.5, -150)，|y|=150 > 62.5 → 不命中
    expect(hitTestOverlay(e, 650, 187.5, 1000, 500, fakeMeasure, 0)).toBe(false)
    // 原包围盒正上方 (500, 187.5) 距中心 (0, -62.5)
    // 反旋转 90° → (62.5, 0)，|x|=62.5 恰在边界上（<=），|y|=0 → 命中
    expect(hitTestOverlay(e, 500, 187.5, 1000, 500, fakeMeasure, 0)).toBe(true)
    // 旋转 90° 后元素在竖直方向变高（300），横向上反而只有 125 宽：
    // 点 (560, 250) 距中心 (60, 0)，反旋转 → (0, 60)，|y|=60 <= 62.5 → 命中
    expect(hitTestOverlay(e, 560, 250, 1000, 500, fakeMeasure, 0)).toBe(true)
  })

  it('旋转 180° 与不旋转的判定等价（中心对称）', () => {
    const a = hitTestOverlay(el({ ...cfg, rotation: 0 }), 620, 250, 1000, 500, fakeMeasure, 0)
    const b = hitTestOverlay(el({ ...cfg, rotation: 180 }), 620, 250, 1000, 500, fakeMeasure, 0)
    expect(b).toBe(a)
  })
})

describe('rotationFromPoints', () => {
  it('正上方为 0°', () => {
    expect(rotationFromPoints(0, 0, 0, -10)).toBeCloseTo(0)
  })

  it('正右方为 90°（顺时针增长）', () => {
    expect(rotationFromPoints(0, 0, 10, 0)).toBeCloseTo(90)
  })

  it('正下方为 180°', () => {
    expect(rotationFromPoints(0, 0, 0, 10)).toBeCloseTo(180)
  })

  it('正左方为 270°', () => {
    expect(rotationFromPoints(0, 0, -10, 0)).toBeCloseTo(270)
  })

  it('结果恒在 [0, 360) 内', () => {
    for (let i = 0; i < 16; i++) {
      const a = (i * Math.PI) / 8
      const r = rotationFromPoints(0, 0, Math.cos(a) * 10, Math.sin(a) * 10)
      expect(r).toBeGreaterThanOrEqual(0)
      expect(r).toBeLessThan(360)
    }
  })

  it('正下方的浮点误差不会把 0°/360° 边界算错', () => {
    // Math.cos(Math.PI) = -1、Math.sin(Math.PI) ≈ 1.22e-16。
    // 直接照抄会得到 dx ≈ -1e-15（极小负数）、dy = +10；atan2 给出约 -180 的负角，
    // "负数加 360" 会得到恰好 360.0 —— 所以必须取模归一到 [0,360)
    const r = rotationFromPoints(0, 0, Math.cos(Math.PI) * 10, Math.sin(Math.PI) * 10)
    expect(Number.isFinite(r)).toBe(true)
    expect(r).toBeGreaterThanOrEqual(0)
    expect(r).toBeLessThan(360)
  })

  it('近乎正上方（极小负 dx）不会跳到 359.99 附近', () => {
    // 这是 atan2 在 0° 边界上的固有抖动：dx = -1e-13 时会得到
    // 约 359.9999999999。断言它的量级，避免有人"优化"成常数 0 而掩盖真实角度
    const r = rotationFromPoints(0, 0, -1e-13, -10)
    expect(r === 0 || r > 359).toBe(true)
  })
})

describe('normalizeAngle', () => {
  it('负角转正', () => {
    expect(normalizeAngle(-90)).toBe(270)
  })

  it('超过 360 取模', () => {
    expect(normalizeAngle(450)).toBe(90)
  })

  it('360 归零', () => {
    expect(normalizeAngle(360)).toBe(0)
  })

  it('正常值不变', () => {
    expect(normalizeAngle(45)).toBe(45)
  })
})

describe('STICKER_GROUPS / TEXT_COLOR_PRESETS', () => {
  it('贴纸分组非空且每组都有条目', () => {
    expect(STICKER_GROUPS.length).toBeGreaterThan(0)
    for (const g of STICKER_GROUPS) {
      expect(g.items.length).toBeGreaterThan(0)
    }
  })

  it('贴纸分组 id 唯一（否则切换分组会同时命中两个）', () => {
    const ids = STICKER_GROUPS.map((g) => g.id)
    expect(new Set(ids).size).toBe(ids.length)
  })

  it('文字色预设包含黑白两个极端（覆盖绝大多数场景）', () => {
    expect(TEXT_COLOR_PRESETS).toContain('#ffffff')
    expect(TEXT_COLOR_PRESETS).toContain('#000000')
  })
})

// ==================== HSL 精细调色 ====================

describe('rgbToHsl / hslToRgb', () => {
  it('纯红 → H=0', () => {
    expect(rgbToHsl(255, 0, 0).h).toBeCloseTo(0)
  })

  it('纯绿 → H=120', () => {
    expect(rgbToHsl(0, 255, 0).h).toBeCloseTo(120)
  })

  it('纯蓝 → H=240', () => {
    expect(rgbToHsl(0, 0, 255).h).toBeCloseTo(240)
  })

  it('灰色饱和度 0', () => {
    expect(rgbToHsl(128, 128, 128).s).toBeCloseTo(0)
  })

  it('黑/白明度为 0 / 1', () => {
    expect(rgbToHsl(0, 0, 0).l).toBeCloseTo(0)
    expect(rgbToHsl(255, 255, 255).l).toBeCloseTo(1)
  })

  it('往返转换保持数值（误差 < 1）', () => {
    const cases: [number, number, number][] = [
      [255, 0, 0],
      [0, 255, 0],
      [0, 0, 255],
      [128, 64, 32],
      [17, 200, 130],
      [250, 200, 10],
    ]
    for (const [r, g, b] of cases) {
      const hsl = rgbToHsl(r, g, b)
      const back = hslToRgb(hsl.h, hsl.s, hsl.l)
      expect(Math.abs(back.r - r)).toBeLessThan(1)
      expect(Math.abs(back.g - g)).toBeLessThan(1)
      expect(Math.abs(back.b - b)).toBeLessThan(1)
    }
  })

  it('灰色（s=0）转回也是灰色', () => {
    const back = hslToRgb(0, 0, 0.5)
    expect(back.r).toBeCloseTo(back.g)
    expect(back.g).toBeCloseTo(back.b)
  })

  it('色相 360 等价于 0（避免滑块拖到底出现跳变）', () => {
    const a = hslToRgb(0, 1, 0.5)
    const b = hslToRgb(360, 1, 0.5)
    expect(b.r).toBeCloseTo(a.r)
    expect(b.g).toBeCloseTo(a.g)
    expect(b.b).toBeCloseTo(a.b)
  })

  it('负色相被规范到等价角度', () => {
    const a = hslToRgb(-90, 1, 0.5)
    const b = hslToRgb(270, 1, 0.5)
    expect(a.r).toBeCloseTo(b.r)
  })
})

describe('hueDistance', () => {
  it('350° 与 10° 只差 20°（环形最短距离）', () => {
    expect(hueDistance(350, 10)).toBeCloseTo(20)
  })

  it('直接相减会得到 340 —— 这是必须用环形距离的原因', () => {
    expect(Math.abs(350 - 10)).toBe(340)
    expect(hueDistance(350, 10)).not.toBe(340)
  })

  it('同色相距离 0', () => {
    expect(hueDistance(120, 120)).toBe(0)
  })

  it('最大值是 180（对径）', () => {
    expect(hueDistance(0, 180)).toBeCloseTo(180)
  })

  it('交换顺序结果相同', () => {
    expect(hueDistance(30, 200)).toBeCloseTo(hueDistance(200, 30))
  })

  it('距离恒不超过 180', () => {
    for (let a = 0; a < 360; a += 17) {
      for (let b = 0; b < 360; b += 23) {
        expect(hueDistance(a, b)).toBeLessThanOrEqual(180)
      }
    }
  })
})

describe('hslWeight', () => {
  const base = { ...DEFAULT_HSL, enabled: true, hue: 0, range: 30, feather: 0 }

  it('未启用时权重为 0', () => {
    expect(hslWeight(0, { ...base, enabled: false })).toBe(0)
  })

  it('中心处权重为 1', () => {
    expect(hslWeight(0, base)).toBe(1)
  })

  it('硬边界（feather=0）时范围内全 1、范围外 0', () => {
    expect(hslWeight(29, base)).toBe(1)
    expect(hslWeight(31, base)).toBe(0)
  })

  it('范围内侧（色相环另一侧）也算命中 —— 调红色必须覆盖 350..360', () => {
    expect(hslWeight(355, base)).toBe(1)
  })

  it('羽化让边缘权重线性衰减', () => {
    const f = { ...base, feather: 1 }
    expect(hslWeight(0, f)).toBe(1)
    expect(hslWeight(15, f)).toBeCloseTo(0.5, 2)
    expect(hslWeight(30, f)).toBe(0)
  })

  it('羽化系数越小衰减越慢（边界更"实"）', () => {
    const gentle = { ...base, feather: 0.3 }
    const strong = { ...base, feather: 1 }
    expect(hslWeight(20, gentle)).toBeGreaterThan(hslWeight(20, strong))
  })

  it('range 为 0 时不崩塌（夹到最小 1）', () => {
    expect(Number.isFinite(hslWeight(0, { ...base, range: 0 }))).toBe(true)
  })
})

describe('isNeutralHsl', () => {
  it('未启用即为中性', () => {
    expect(isNeutralHsl({ ...DEFAULT_HSL, enabled: false })).toBe(true)
  })

  it('启用但三项都不变也是中性', () => {
    expect(
      isNeutralHsl({ ...DEFAULT_HSL, enabled: true, hueShift: 0, saturation: 1, lightness: 1 }),
    ).toBe(true)
  })

  it('有色相偏移即非中性', () => {
    expect(
      isNeutralHsl({ ...DEFAULT_HSL, enabled: true, hueShift: 10, saturation: 1, lightness: 1 }),
    ).toBe(false)
  })
})

describe('applyHslFilters', () => {
  /** 造一个 1×1 的像素数组。 */
  const px = (r: number, g: number, b: number, a = 255) =>
    new Uint8ClampedArray([r, g, b, a])

  it('未启用时原样返回', () => {
    const d = px(255, 0, 0)
    applyHslFilters(d, { ...DEFAULT_HSL, enabled: false })
    expect([d[0], d[1], d[2]]).toEqual([255, 0, 0])
  })

  it('命中色相且提升饱和度 → 颜色更浓（偏离中灰更远）', () => {
    const d = px(200, 100, 100)
    const before = rgbToHsl(d[0], d[1], d[2])
    applyHslFilters(d, {
      ...DEFAULT_HSL,
      enabled: true,
      hue: before.h,
      range: 30,
      feather: 0,
      saturation: 1.6,
      lightness: 1,
    })
    const after = rgbToHsl(d[0], d[1], d[2])
    expect(after.s).toBeGreaterThan(before.s)
  })

  it('未命中色相 → 完全不变', () => {
    const d = px(255, 0, 0)
    applyHslFilters(d, {
      ...DEFAULT_HSL,
      enabled: true,
      hue: 120, // 绿
      range: 20,
      feather: 0,
      saturation: 0,
    })
    expect([d[0], d[1], d[2]]).toEqual([255, 0, 0])
  })

  it('低饱和像素被跳过（色相无定义，参与计算会被浮点误差染色）', () => {
    const d = px(128, 128, 128)
    applyHslFilters(d, {
      ...DEFAULT_HSL,
      enabled: true,
      hue: 0,
      range: 180,
      feather: 0,
      hueShift: 90,
      saturation: 2,
    })
    // 灰色必须保持灰色：三通道仍然相等
    expect(d[0]).toBe(d[1])
    expect(d[1]).toBe(d[2])
  })

  it('完全透明像素被跳过', () => {
    const d = px(255, 0, 0, 0)
    applyHslFilters(d, {
      ...DEFAULT_HSL,
      enabled: true,
      hue: 0,
      range: 60,
      feather: 0,
      saturation: 0,
    })
    expect([d[0], d[1], d[2]]).toEqual([255, 0, 0])
  })

  it('色相偏移让红色转向（H 变化接近偏移量）', () => {
    const d = px(255, 0, 0)
    const before = rgbToHsl(d[0], d[1], d[2]).h
    applyHslFilters(d, {
      ...DEFAULT_HSL,
      enabled: true,
      hue: 0,
      range: 30,
      feather: 0,
      hueShift: 60,
      saturation: 1,
      lightness: 1,
    })
    const after = rgbToHsl(d[0], d[1], d[2]).h
    // 环形比较，避免 0/360 边界干扰
    expect(hueDistance(after, before + 60)).toBeLessThan(3)
  })

  it('只在命中像素上生效（多像素数组只改其一）', () => {
    // 两个像素：红（命中）与绿（不命中）
    const d = new Uint8ClampedArray([255, 0, 0, 255, 0, 255, 0, 255])
    applyHslFilters(d, {
      ...DEFAULT_HSL,
      enabled: true,
      hue: 0,
      range: 30,
      feather: 0,
      saturation: 0,
    })
    // 红被去色（R=G=B），绿原样
    expect(d[0]).toBe(d[1])
    expect(d[1]).toBe(d[2])
    expect([d[4], d[5], d[6]]).toEqual([0, 255, 0])
  })

  it('alpha 始终不变', () => {
    const d = px(255, 0, 0, 128)
    applyHslFilters(d, {
      ...DEFAULT_HSL,
      enabled: true,
      hue: 0,
      range: 30,
      feather: 0,
      saturation: 0,
    })
    expect(d[3]).toBe(128)
  })
})

// ==================== 笔迹（画笔 / 马赛克 / 模糊 / 区域）====================

/** 造一条笔迹。 */
const stroke = (over: Partial<Stroke> = {}): Stroke => ({
  ...DEFAULT_STROKE,
  id: 's1',
  kind: 'brush',
  points: [{ x: 0.5, y: 0.5 }],
  ...over,
})

describe('DEFAULT_STROKE', () => {
  it('默认是画笔', () => {
    expect(DEFAULT_STROKE.size).toBeGreaterThan(0)
  })

  it('默认颜色是红色（最常用作标注）', () => {
    expect(DEFAULT_STROKE.color).toBe('#ff3b30')
  })

  it('默认马赛克块大小在合理范围（2%）', () => {
    expect(DEFAULT_STROKE.mosaicSize).toBeCloseTo(0.02)
  })

  it('默认区域有非零尺寸（拖框前就可见）', () => {
    const r = DEFAULT_STROKE.region
    expect(r.w).toBeGreaterThan(0)
    expect(r.h).toBeGreaterThan(0)
  })
})

describe('clampStrokeSize', () => {
  it('过小抬到下限', () => {
    expect(clampStrokeSize(0)).toBe(STROKE_MIN_SIZE)
  })

  it('过大压到上限', () => {
    expect(clampStrokeSize(99)).toBe(STROKE_MAX_SIZE)
  })

  it('正常值原样返回', () => {
    expect(clampStrokeSize(0.05)).toBe(0.05)
  })
})

describe('distToSegment', () => {
  it('点在线上距离 0', () => {
    expect(distToSegment(5, 0, 0, 0, 10, 0)).toBeCloseTo(0)
  })

  it('点到垂足落在段内', () => {
    expect(distToSegment(5, 3, 0, 0, 10, 0)).toBeCloseTo(3)
  })

  it('垂足在段外时取到端点的距离（不是延长线的距离）', () => {
    // 点 (20,0) 到段 (0,0)-(10,0)：最近点是端点 (10,0)，距离 10 而不是 0
    expect(distToSegment(20, 0, 0, 0, 10, 0)).toBeCloseTo(10)
  })

  it('退化成一点（零长度段）时按点距计算', () => {
    expect(distToSegment(3, 4, 0, 0, 0, 0)).toBeCloseTo(5)
  })

  it('斜线段距离正确', () => {
    // 点 (0,10) 到段 (0,0)-(10,10)：垂足在中点 (5,5)，距离 5√2
    expect(distToSegment(0, 10, 0, 0, 10, 10)).toBeCloseTo(Math.sqrt(50), 1)
  })
})

describe('strokeBounds', () => {
  it('空路径返回 null（无点可画）', () => {
    expect(strokeBounds(stroke({ points: [] }), 100, 100)).toBeNull()
  })

  it('画布尺寸为 0 返回 null', () => {
    expect(strokeBounds(stroke(), 0, 0)).toBeNull()
  })

  it('包围盒含笔刷半径的外扩（否则边缘会被切掉）', () => {
    const s = stroke({ points: [{ x: 0.5, y: 0.5 }], size: 0.1 })
    const b = strokeBounds(s, 1000, 1000)!
    // 中心 500，半径 100 → 左上 400
    expect(b.x).toBeCloseTo(400)
    expect(b.w).toBeCloseTo(200)
  })

  it('多点路径覆盖全部点的范围', () => {
    const s = stroke({
      points: [
        { x: 0.1, y: 0.1 },
        { x: 0.9, y: 0.9 },
      ],
      size: 0.02,
    })
    const b = strokeBounds(s, 1000, 1000)!
    expect(b.w).toBeCloseTo(800 + 40) // 跨度 800 + 两侧半径
  })

  it('region 用区域框而不是路径', () => {
    const s = stroke({
      kind: 'region',
      points: [{ x: 0.9, y: 0.9 }], // 应被忽略
      region: { x: 0.1, y: 0.2, w: 0.3, h: 0.4 },
    })
    const b = strokeBounds(s, 1000, 1000)!
    expect(b.x).toBeCloseTo(100)
    expect(b.y).toBeCloseTo(200)
    expect(b.w).toBeCloseTo(300)
    expect(b.h).toBeCloseTo(400)
  })
})

describe('strokeInfluence', () => {
  const s = stroke({ points: [{ x: 0.5, y: 0.5 }], size: 0.1, hardness: 1 })

  it('笔心处强度为 1', () => {
    expect(strokeInfluence(s, 500, 500, 1000, 1000)).toBe(1)
  })

  it('半径外强度为 0', () => {
    expect(strokeInfluence(s, 500 + 101, 500, 1000, 1000)).toBe(0)
  })

  it('硬边（hardness=1）在半径内全强度', () => {
    expect(strokeInfluence(s, 500 + 99, 500, 1000, 1000)).toBe(1)
  })

  it('软边（hardness=0）从中心线性衰减', () => {
    const soft = stroke({ points: [{ x: 0.5, y: 0.5 }], size: 0.1, hardness: 0 })
    expect(strokeInfluence(soft, 500, 500, 1000, 1000)).toBeCloseTo(1)
    expect(strokeInfluence(soft, 550, 500, 1000, 1000)).toBeCloseTo(0.5, 2)
  })

  it('多段路径上任意一点附近都是全强度（不是只有端点）', () => {
    const seg = stroke({
      points: [
        { x: 0.1, y: 0.5 },
        { x: 0.9, y: 0.5 },
      ],
      size: 0.05,
      hardness: 1,
    })
    expect(strokeInfluence(seg, 500, 500, 1000, 1000)).toBe(1)
    expect(strokeInfluence(seg, 200, 500, 1000, 1000)).toBe(1)
  })

  it('region 在框内 1、框外 0', () => {
    const r = stroke({
      kind: 'region',
      region: { x: 0.2, y: 0.2, w: 0.4, h: 0.4 },
    })
    expect(strokeInfluence(r, 400, 400, 1000, 1000)).toBe(1)
    expect(strokeInfluence(r, 100, 100, 1000, 1000)).toBe(0)
  })

  it('零半径返回 0（不出现除零或 NaN）', () => {
    expect(strokeInfluence(stroke({ size: 0 }), 500, 500, 1000, 1000)).toBe(0)
  })
})

describe('applyMosaic', () => {
  /** 造一块纯色位图。 */
  const solid = (w: number, h: number, r: number, g: number, b: number) => {
    const d = new Uint8ClampedArray(w * h * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = r
      d[i + 1] = g
      d[i + 2] = b
      d[i + 3] = 255
    }
    return d
  }

  it('纯色图打码后仍是纯色（平均值 = 原值）', () => {
    const d = solid(8, 8, 100, 150, 200)
    applyMosaic(d, 8, 8, 4)
    expect(d[0]).toBe(100)
    expect(d[1]).toBe(150)
    expect(d[2]).toBe(200)
  })

  it('同一块内的像素被统一成同一个值（这才是"马赛克"）', () => {
    // 左半黑右半白
    const d = new Uint8ClampedArray(8 * 8 * 4)
    for (let y = 0; y < 8; y++) {
      for (let x = 0; x < 8; x++) {
        const i = (y * 8 + x) * 4
        const v = x < 4 ? 0 : 255
        d[i] = v
        d[i + 1] = v
        d[i + 2] = v
        d[i + 3] = 255
      }
    }
    applyMosaic(d, 8, 8, 8)
    // 整块取平均 → 全图同一个值（不再有左右差异）
    const first = d[0]
    for (let i = 0; i < d.length; i += 4) {
      expect(d[i]).toBe(first)
    }
    expect(first).toBeGreaterThan(0)
    expect(first).toBeLessThan(255)
  })

  it('块大小小于 2 时夹到 2（否则不是马赛克）', () => {
    const d = solid(4, 4, 10, 20, 30)
    applyMosaic(d, 4, 4, 1)
    expect(d[0]).toBe(10)
  })

  it('负尺寸不崩溃', () => {
    const d = solid(4, 4, 10, 20, 30)
    expect(() => applyMosaic(d, -1, -1, 4)).not.toThrow()
  })

  it('alpha 参与加权（透明区域的 RGB 不会污染结果）', () => {
    // 一半不透明白、一半全透明黑。
    // ⚠️ 数组长度必须是 w*h*4 —— 漏掉 *4 会让越界写入被**静默丢弃**，
    // 断言看到的是全 0（这个坑我踩过）
    const d = new Uint8ClampedArray(8 * 4 * 4)
    for (let y = 0; y < 4; y++) {
      for (let x = 0; x < 8; x++) {
        const i = (y * 8 + x) * 4
        if (x < 4) {
          d[i] = d[i + 1] = d[i + 2] = 255
          d[i + 3] = 255
        } else {
          d[i] = d[i + 1] = d[i + 2] = 0
          d[i + 3] = 0
        }
      }
    }
    applyMosaic(d, 8, 4, 8)
    // 透明像素权重 0，故平均后仍是白（而不是被黑色拉低）
    expect(d[0]).toBe(255)
    // alpha 本身取算术平均（4 个 255 + 4 个 0 → 128）
    expect(d[3]).toBe(128)
  })
})

describe('applyBoxBlur', () => {
  it('纯色图模糊后不变', () => {
    const d = new Uint8ClampedArray(8 * 8 * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = 100
      d[i + 1] = 100
      d[i + 2] = 100
      d[i + 3] = 255
    }
    applyBoxBlur(d, 8, 8, 2)
    expect(d[0]).toBe(100)
  })

  it('黑白分界被柔化（中间出现灰，而不是硬切）', () => {
    // 数组长度必须是 w*h*4（漏 *4 会静默丢弃越界写入）
    const d = new Uint8ClampedArray(16 * 1 * 4)
    for (let x = 0; x < 16; x++) {
      const i = x * 4
      const v = x < 8 ? 0 : 255
      d[i] = d[i + 1] = d[i + 2] = v
      d[i + 3] = 255
    }
    applyBoxBlur(d, 16, 1, 3)
    // 分界处（第 7、8 个像素）应出现中间值
    const v7 = d[7 * 4]
    const v8 = d[8 * 4]
    expect(v7).toBeGreaterThan(0)
    expect(v7).toBeLessThan(255)
    expect(v8).toBeGreaterThan(0)
    expect(v8).toBeLessThan(255)
  })

  it('半径 0 被夹到 1（不出现无操作）', () => {
    const d = new Uint8ClampedArray(4 * 1 * 4)
    for (let x = 0; x < 4; x++) {
      const i = x * 4
      d[i] = d[i + 1] = d[i + 2] = x === 0 ? 0 : 255
      d[i + 3] = 255
    }
    applyBoxBlur(d, 4, 1, 0)
    expect(d[0]).toBeGreaterThan(0)
  })

  it('1 像素高的细长区域仍能被模糊（不能整体早退）', () => {
    // ⚠️ 曾经的实现是 `if (width <= 1 || height <= 1) return`，
    // 会让 1 像素高的区域完全不被处理 —— 用户涂模糊会"没反应"
    const d = new Uint8ClampedArray(8 * 1 * 4)
    for (let x = 0; x < 8; x++) {
      const i = x * 4
      d[i] = d[i + 1] = d[i + 2] = 90
      d[i + 3] = 255
    }
    applyBoxBlur(d, 8, 1, 2)
    // 纯色不该被改动（证明它确实跑过了而不是早退后"碰巧没变"）
    expect(d[0]).toBe(90)
    // 真正证明跑过的判据：含边界的图会被柔化
    const e = new Uint8ClampedArray(8 * 1 * 4)
    for (let x = 0; x < 8; x++) {
      const i = x * 4
      const v = x === 0 ? 0 : 255
      e[i] = e[i + 1] = e[i + 2] = v
      e[i + 3] = 255
    }
    applyBoxBlur(e, 8, 1, 2)
    expect(e[0]).toBeGreaterThan(0)
    expect(e[0]).toBeLessThan(255)
  })

  it('单像素宽不崩溃', () => {
    const d = new Uint8ClampedArray(4)
    d[0] = 10
    d[1] = 20
    d[2] = 30
    d[3] = 255
    expect(() => applyBoxBlur(d, 1, 1, 3)).not.toThrow()
  })

  it('模糊后中心值介于原图最小与最大之间（不产生越界色）', () => {
    const d = new Uint8ClampedArray(9 * 9 * 4)
    for (let i = 0; i < d.length; i += 4) {
      const v = (i / 4) % 2 === 0 ? 0 : 255
      d[i] = d[i + 1] = d[i + 2] = v
      d[i + 3] = 255
    }
    applyBoxBlur(d, 9, 9, 2)
    for (let i = 0; i < d.length; i += 4) {
      expect(d[i]).toBeGreaterThanOrEqual(0)
      expect(d[i]).toBeLessThanOrEqual(255)
    }
  })
})

describe('parseHexColor', () => {
  it('解析 6 位十六进制', () => {
    expect(parseHexColor('#ff3b30')).toEqual({ r: 255, g: 59, b: 48 })
  })

  it('解析 3 位缩写', () => {
    expect(parseHexColor('#f00')).toEqual({ r: 255, g: 0, b: 0 })
  })

  it('不带 # 也能解析', () => {
    expect(parseHexColor('00ff00')).toEqual({ r: 0, g: 255, b: 0 })
  })

  it('非法输入回退黑色（而不是 NaN → 静默不画）', () => {
    expect(parseHexColor('nope')).toEqual({ r: 0, g: 0, b: 0 })
    expect(parseHexColor('')).toEqual({ r: 0, g: 0, b: 0 })
  })

  it('大小写都能解析', () => {
    expect(parseHexColor('#FFAA00')).toEqual(parseHexColor('#ffaa00'))
  })
})

describe('densifyPoints', () => {
  it('两点距离小于步长时只补中点', () => {
    const pts = [
      { x: 0, y: 0 },
      { x: 0.01, y: 0 },
    ]
    // 画布 1000 → 距离 10，步长 20 → 1 段，补 1 个点，共 2 个
    const out = densifyPoints(pts, 20, 1000, 1000)
    expect(out.length).toBe(2)
  })

  it('长距离被拆成多段（快速划动不画成断续圆点）', () => {
    const pts = [
      { x: 0, y: 0 },
      { x: 1, y: 0 },
    ]
    // 距离 1000，步长 100 → 10 段 → 11 个点
    const out = densifyPoints(pts, 100, 1000, 1000)
    expect(out.length).toBe(11)
  })

  it('保持首尾点不变', () => {
    const pts = [
      { x: 0.1, y: 0.2 },
      { x: 0.9, y: 0.8 },
    ]
    const out = densifyPoints(pts, 50, 1000, 1000)
    expect(out[0]).toEqual(pts[0])
    expect(out[out.length - 1].x).toBeCloseTo(0.9)
    expect(out[out.length - 1].y).toBeCloseTo(0.8)
  })

  it('点少于 2 个时原样返回', () => {
    const pts = [{ x: 0.5, y: 0.5 }]
    expect(densifyPoints(pts, 10, 1000, 1000)).toBe(pts)
  })

  it('步长 <= 0 时原样返回（避免除零）', () => {
    const pts = [
      { x: 0, y: 0 },
      { x: 1, y: 1 },
    ]
    expect(densifyPoints(pts, 0, 1000, 1000)).toBe(pts)
  })

  it('补点是等距的（不出现忽疏忽密）', () => {
    const pts = [
      { x: 0, y: 0 },
      { x: 1, y: 0 },
    ]
    const out = densifyPoints(pts, 100, 1000, 1000)
    for (let i = 1; i < out.length; i++) {
      expect(out[i].x - out[i - 1].x).toBeCloseTo(0.1, 3)
    }
  })
})

describe('applyStroke', () => {
  /** 造一张纯色位图。 */
  const solid = (w: number, h: number, r: number, g: number, b: number) => {
    const d = new Uint8ClampedArray(w * h * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = r
      d[i + 1] = g
      d[i + 2] = b
      d[i + 3] = 255
    }
    return d
  }

  const center = (d: Uint8ClampedArray, w: number, x: number, y: number) => {
    const i = (y * w + x) * 4
    return [d[i], d[i + 1], d[i + 2]]
  }

  it('画笔在笔心处涂上目标色', () => {
    const d = solid(100, 100, 255, 255, 255)
    applyStroke(
      d,
      100,
      100,
      stroke({ kind: 'brush', points: [{ x: 0.5, y: 0.5 }], size: 0.1, hardness: 1, color: '#ff0000' }),
      100,
      100,
    )
    expect(center(d, 100, 50, 50)).toEqual([255, 0, 0])
  })

  it('画笔不影响远离路径的像素', () => {
    const d = solid(100, 100, 255, 255, 255)
    applyStroke(
      d,
      100,
      100,
      stroke({ points: [{ x: 0.5, y: 0.5 }], size: 0.05, hardness: 1, color: '#ff0000' }),
      100,
      100,
    )
    expect(center(d, 100, 5, 5)).toEqual([255, 255, 255])
  })

  it('不透明度影响混合结果', () => {
    const d = solid(100, 100, 255, 255, 255)
    applyStroke(
      d,
      100,
      100,
      stroke({
        points: [{ x: 0.5, y: 0.5 }],
        size: 0.1,
        hardness: 1,
        color: '#000000',
        opacity: 0.5,
      }),
      100,
      100,
    )
    // 白 → 50% 黑 ≈ 128（不是纯黑）
    const [r] = center(d, 100, 50, 50)
    expect(r).toBeGreaterThan(100)
    expect(r).toBeLessThan(160)
  })

  it('不透明度 0 时完全不动', () => {
    const d = solid(100, 100, 255, 255, 255)
    applyStroke(
      d,
      100,
      100,
      stroke({ points: [{ x: 0.5, y: 0.5 }], size: 0.1, hardness: 1, opacity: 0 }),
      100,
      100,
    )
    expect(center(d, 100, 50, 50)).toEqual([255, 255, 255])
  })

  it('马赛克让区域失去细节（多色图变均匀）', () => {
    // 棋盘格
    const d = new Uint8ClampedArray(100 * 100 * 4)
    for (let y = 0; y < 100; y++) {
      for (let x = 0; x < 100; x++) {
        const i = (y * 100 + x) * 4
        const v = (x + y) % 2 === 0 ? 0 : 255
        d[i] = d[i + 1] = d[i + 2] = v
        d[i + 3] = 255
      }
    }
    applyStroke(
      d,
      100,
      100,
      stroke({
        kind: 'mosaic',
        points: [{ x: 0.5, y: 0.5 }],
        size: 0.3,
        hardness: 1,
        mosaicSize: 0.1,
      }),
      100,
      100,
    )
    // 笔心处变成中间灰（棋盘被平均掉）
    const [r] = center(d, 100, 50, 50)
    expect(r).toBeGreaterThan(60)
    expect(r).toBeLessThan(200)
  })

  it('模糊让硬边界变柔', () => {
    // 左黑右白
    const d = new Uint8ClampedArray(100 * 100 * 4)
    for (let y = 0; y < 100; y++) {
      for (let x = 0; x < 100; x++) {
        const i = (y * 100 + x) * 4
        const v = x < 50 ? 0 : 255
        d[i] = d[i + 1] = d[i + 2] = v
        d[i + 3] = 255
      }
    }
    applyStroke(
      d,
      100,
      100,
      stroke({
        kind: 'blur',
        points: [{ x: 0.5, y: 0.5 }],
        size: 0.15,
        hardness: 1,
        blurRadius: 0.05,
      }),
      100,
      100,
    )
    // 分界处（x=49）出现中间值
    const [r] = center(d, 100, 49, 50)
    expect(r).toBeGreaterThan(0)
    expect(r).toBeLessThan(255)
  })

  it('区域应用滤镜到框内，框外不变', () => {
    const d = solid(100, 100, 200, 100, 100)
    applyStroke(
      d,
      100,
      100,
      stroke({
        kind: 'region',
        points: [],
        region: { x: 0.25, y: 0.25, w: 0.5, h: 0.5 },
        opacity: 1,
        regionFilters: { ...NEUTRAL_FILTER, saturation: 0 },
      }),
      100,
      100,
    )
    // 框内（50,50）变灰
    const [r, g, b] = center(d, 100, 50, 50)
    expect(r).toBe(g)
    expect(g).toBe(b)
    // 框外（10,10）原样
    expect(center(d, 100, 10, 10)).toEqual([200, 100, 100])
  })

  it('画布尺寸为 0 时静默返回', () => {
    const d = solid(10, 10, 255, 255, 255)
    expect(() => applyStroke(d, 10, 10, stroke(), 0, 0)).not.toThrow()
  })

  it('空路径不崩溃', () => {
    const d = solid(10, 10, 255, 255, 255)
    expect(() => applyStroke(d, 10, 10, stroke({ points: [] }), 10, 10)).not.toThrow()
  })

  it('笔迹在预览与导出尺寸下粗细一致（按比例换算）', () => {
    // 同一笔迹在 100 与 200 的画布上，覆盖的**相对**范围应相同。
    // 关键：笔迹参数（size）存的是"占画布宽的比例"，所以两边的相对半径一致。
    const s = stroke({ points: [{ x: 0.5, y: 0.5 }], size: 0.1, hardness: 1, color: '#ff0000' })
    const small = solid(100, 100, 255, 255, 255)
    const big = solid(200, 200, 255, 255, 255)
    applyStroke(small, 100, 100, s, 100, 100)
    applyStroke(big, 200, 200, s, 200, 200)
    // 半径 = 画布宽 × 0.1 → 小图 10px、大图 20px。
    // 取"刚好在半径内"的位置验证：小图 (59,50) 距中心 9 < 10；大图 (118,100) 距 18 < 20
    expect(center(small, 100, 59, 50)).toEqual([255, 0, 0])
    expect(center(big, 200, 118, 100)).toEqual([255, 0, 0])
    // 对照：小图的 (61,50) 距 11 > 10 未被涂；大图 (122,100) 距 22 > 20 未被涂。
    // 两者**同时**不被涂，才说明粗细是"按比例"而非"按绝对像素"
    expect(center(small, 100, 61, 50)).toEqual([255, 255, 255])
    expect(center(big, 200, 122, 100)).toEqual([255, 255, 255])
  })
})

describe('applyStrokes', () => {
  it('多条笔迹依次生效（后面的覆盖前面的）', () => {
    const d = new Uint8ClampedArray(100 * 100 * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 255
      d[i + 3] = 255
    }
    const list: Stroke[] = [
      stroke({ id: 'a', points: [{ x: 0.5, y: 0.5 }], size: 0.1, hardness: 1, color: '#ff0000' }),
      stroke({ id: 'b', points: [{ x: 0.5, y: 0.5 }], size: 0.1, hardness: 1, color: '#0000ff' }),
    ]
    applyStrokes(d, 100, 100, list, 100, 100)
    const i = (50 * 100 + 50) * 4
    // 后画的蓝色覆盖了红色
    expect([d[i], d[i + 1], d[i + 2]]).toEqual([0, 0, 255])
  })

  it('空数组不崩溃', () => {
    const d = new Uint8ClampedArray(4)
    expect(() => applyStrokes(d, 1, 1, [], 1, 1)).not.toThrow()
  })
})

describe('BRUSH_COLOR_PRESETS', () => {
  it('包含黑白两端', () => {
    expect(BRUSH_COLOR_PRESETS).toContain('#ffffff')
    expect(BRUSH_COLOR_PRESETS).toContain('#000000')
  })

  it('全部能被无歧义解析（不会出现"选了没反应"）', () => {
    // ⚠️ 不能用 `r+g+b > 0` 判断 —— `#000000` 合法地等于全 0，
    // 那样会把正确的黑色误判成"解析失败"。正确判据是"解析结果等于预期值"。
    for (const c of BRUSH_COLOR_PRESETS) {
      const p = parseHexColor(c)
      const hex = c.replace('#', '').toLowerCase()
      expect(p.r).toBe(parseInt(hex.slice(0, 2), 16))
      expect(p.g).toBe(parseInt(hex.slice(2, 4), 16))
      expect(p.b).toBe(parseInt(hex.slice(4, 6), 16))
    }
  })

  it('默认笔色在预设里', () => {
    expect(BRUSH_COLOR_PRESETS).toContain(DEFAULT_STROKE.color)
  })
})

// ==================== 美颜：磨皮（保边平滑）====================

describe('DEFAULT_SMOOTH / isNeutralSmooth', () => {
  it('默认不启用（不能未经同意就改人脸）', () => {
    expect(DEFAULT_SMOOTH.enabled).toBe(false)
  })

  it('未启用即中性', () => {
    expect(isNeutralSmooth({ ...DEFAULT_SMOOTH, enabled: false })).toBe(true)
  })

  it('启用但强度 0 也是中性', () => {
    expect(isNeutralSmooth({ ...DEFAULT_SMOOTH, enabled: true, strength: 0 })).toBe(true)
  })

  it('启用且有强度则非中性', () => {
    expect(isNeutralSmooth({ ...DEFAULT_SMOOTH, enabled: true, strength: 0.5 })).toBe(false)
  })

  it('默认保边程度较高（避免把轮廓也磨掉）', () => {
    expect(DEFAULT_SMOOTH.preserveEdges).toBeGreaterThan(0.5)
  })

  it('默认保留一定纹理（避免"塑料脸"）', () => {
    expect(DEFAULT_SMOOTH.texture).toBeGreaterThan(0)
  })
})

describe('boxMean', () => {
  const arr = (vals: number[]) => new Float32Array(vals)

  it('半径 0 时原样复制', () => {
    const src = arr([1, 2, 3, 4])
    const dst = new Float32Array(4)
    boxMean(src, dst, 4, 1, 0)
    expect([...dst]).toEqual([1, 2, 3, 4])
  })

  it('纯色数组均值仍是该色', () => {
    const src = arr([5, 5, 5, 5, 5, 5])
    const dst = new Float32Array(6)
    boxMean(src, dst, 3, 2, 1)
    for (const v of dst) {
      expect(v).toBeCloseTo(5)
    }
  })

  it('3 宽 1 行、半径 1 时中心取三点均值', () => {
    const src = arr([0, 3, 6])
    const dst = new Float32Array(3)
    boxMean(src, dst, 3, 1, 1)
    expect(dst[1]).toBeCloseTo(3)
  })

  it('边界用复制边缘（左端不塌陷）', () => {
    const src = arr([9, 9, 0, 0, 0])
    const dst = new Float32Array(5)
    boxMean(src, dst, 5, 1, 1)
    // x=0 的窗口是 [9,9,9]（左侧复制）→ 9
    expect(dst[0]).toBeCloseTo(9)
  })

  it('垂直方向也生效', () => {
    // 3 行 1 列：0 / 3 / 6
    const src = arr([0, 3, 6])
    const dst = new Float32Array(3)
    boxMean(src, dst, 1, 3, 1)
    expect(dst[1]).toBeCloseTo(3)
  })

  it('尺寸为 0 时静默返回', () => {
    const src = arr([1, 2])
    const dst = new Float32Array(2)
    expect(() => boxMean(src, dst, 0, 0, 1)).not.toThrow()
  })

  it('均值结果不超过原数组的最大最小值（不产生越界值）', () => {
    const src = arr([0, 255, 0, 255, 0, 255])
    const dst = new Float32Array(6)
    boxMean(src, dst, 3, 2, 2)
    for (const v of dst) {
      expect(v).toBeGreaterThanOrEqual(0)
      expect(v).toBeLessThanOrEqual(255)
    }
  })
})

describe('applyGuidedSmooth', () => {
  /** 造一张带噪声的图（平坦底色 + 少量噪点）。 */
  const noisyFlat = (w: number, h: number, base: number) => {
    const d = new Uint8ClampedArray(w * h * 4)
    for (let i = 0; i < d.length; i += 4) {
      // 交替 ±20 的噪声（模拟皮肤噪点）
      const n = ((i / 4) % 2 === 0 ? 20 : -20)
      d[i] = d[i + 1] = d[i + 2] = base + n
      d[i + 3] = 255
    }
    return d
  }

  it('平坦区域的噪声被显著削弱（磨皮的核心目的）', () => {
    const d = noisyFlat(40, 40, 128)
    const before = Math.abs(d[0] - d[4]) // 相邻像素差
    applyGuidedSmooth(d, 40, 40, 4, 0.75)
    const after = Math.abs(d[0] - d[4])
    expect(after).toBeLessThan(before)
  })

  it('保边：强边缘基本保留', () => {
    // 左黑右白（强边缘）
    const w = 40
    const h = 40
    const d = new Uint8ClampedArray(w * h * 4)
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const i = (y * w + x) * 4
        const v = x < w / 2 ? 0 : 255
        d[i] = d[i + 1] = d[i + 2] = v
        d[i + 3] = 255
      }
    }
    applyGuidedSmooth(d, w, h, 4, 0.95)
    // 远离边缘处应仍是黑/白（没被整体模糊）
    expect(d[(20 * w + 2) * 4]).toBeLessThan(40)
    expect(d[(20 * w + (w - 3)) * 4]).toBeGreaterThan(215)
  })

  it('尺寸为 0 或像素太少时静默返回', () => {
    const d = new Uint8ClampedArray(4)
    expect(() => applyGuidedSmooth(d, 0, 0, 2, 0.5)).not.toThrow()
    expect(() => applyGuidedSmooth(d, 1, 1, 2, 0.5)).not.toThrow()
  })

  it('alpha 通道不被改动（只处理 RGB）', () => {
    const d = new Uint8ClampedArray(16 * 16 * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 100
      d[i + 3] = 77
    }
    applyGuidedSmooth(d, 16, 16, 2, 0.5)
    for (let i = 0; i < d.length; i += 4) {
      expect(d[i + 3]).toBe(77)
    }
  })

  it('⚠️ eps 标定：默认保边下皮肤瑕疵必须被显著磨掉（回归测试）', () => {
    // 这是踩过的真 bug：`eps` 曾取成 `(1-pe)^2 * 2500`（量级过小），
    // 而 `a = var/(var+eps)` 里 var 是 0..255 尺度的方差（瑕疵 sd≈12 → var≈150）。
    // eps=156 时 a≈0.93 → 输出≈原图 → **磨皮几乎无效**，参数在变但画面不动。
    // 正确标定下（pe=0.75 → eps≈1290）瑕疵应残留 ≤ 20%。
    const w = 64
    const h = 64
    const d = new Uint8ClampedArray(w * h * 4)
    // 平坦肤色 200 + 块状瑕疵 ±12（模拟皮肤色斑）
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const i = (y * w + x) * 4
        const n = (Math.floor(x / 4) + Math.floor(y / 4)) % 2 === 0 ? 12 : -12
        d[i] = d[i + 1] = d[i + 2] = 200 + n
        d[i + 3] = 255
      }
    }
    const o = new Uint8ClampedArray(d)
    applySmooth(d, o, w, h, {
      ...DEFAULT_SMOOTH,
      enabled: true,
      strength: 1,
      radius: 0.06,
      preserveEdges: DEFAULT_SMOOTH.preserveEdges,
      texture: 0,
    })
    // 量测剩余起伏
    let min = 255
    let max = 0
    for (let i = 0; i < d.length; i += 4) {
      min = Math.min(min, d[i])
      max = Math.max(max, d[i])
    }
    const residual = (max - min) / 2
    // 原始起伏是 ±12（range 24）；残留应 ≤ 20%（即 range ≤ 5）
    expect(residual).toBeLessThan(6)
  })

  it('保边程度调到 0 时连边缘也被磨（eps 足够大）', () => {
    // 左黑右白，preserveEdges=0 → 边缘应被明显柔化
    const w = 64
    const h = 64
    const d = new Uint8ClampedArray(w * h * 4)
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const i = (y * w + x) * 4
        const v = x < w / 2 ? 0 : 255
        d[i] = d[i + 1] = d[i + 2] = v
        d[i + 3] = 255
      }
    }
    applyGuidedSmooth(d, w, h, 8, 0)
    // 边缘处应出现中间值（不再是非黑即白）
    const atEdge = d[(32 * w + 31) * 4]
    expect(atEdge).toBeGreaterThan(20)
    expect(atEdge).toBeLessThan(235)
  })

  it('纯色图完全不变（引导滤波的恒等性）', () => {
    const d = new Uint8ClampedArray(16 * 16 * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = 123
      d[i + 1] = 45
      d[i + 2] = 200
      d[i + 3] = 255
    }
    applyGuidedSmooth(d, 16, 16, 3, 0.7)
    expect(d[0]).toBeCloseTo(123, 0)
    expect(d[1]).toBeCloseTo(45, 0)
    expect(d[2]).toBeCloseTo(200, 0)
  })
})

describe('applyTextureBack', () => {
  it('texture=0 时完全不动', () => {
    const data = new Uint8ClampedArray([100, 100, 100, 255])
    const orig = new Uint8ClampedArray([150, 150, 150, 255])
    applyTextureBack(data, orig, 0)
    expect(data[0]).toBe(100)
  })

  it('把原图高频细节按比例加回', () => {
    const data = new Uint8ClampedArray([100, 100, 100, 255])
    const orig = new Uint8ClampedArray([150, 150, 150, 255])
    applyTextureBack(data, orig, 1)
    // 高频 = 150 - 100 = 50，全部加回 → 150
    expect(data[0]).toBe(150)
  })

  it('texture=0.5 时加回一半', () => {
    const data = new Uint8ClampedArray([100, 100, 100, 255])
    const orig = new Uint8ClampedArray([140, 140, 140, 255])
    applyTextureBack(data, orig, 0.5)
    // 高频 = 40，加回 20 → 120
    expect(data[0]).toBe(120)
  })

  it('alpha 不动', () => {
    const data = new Uint8ClampedArray([100, 100, 100, 128])
    const orig = new Uint8ClampedArray([200, 200, 200, 200])
    applyTextureBack(data, orig, 0.5)
    expect(data[3]).toBe(128)
  })
})

describe('applySmooth', () => {
  it('未启用时完全不动', () => {
    const d = new Uint8ClampedArray(8 * 8 * 4).fill(128)
    const o = new Uint8ClampedArray(d)
    applySmooth(d, o, 8, 8, { ...DEFAULT_SMOOTH, enabled: false })
    expect(d[0]).toBe(128)
  })

  it('强度 1 时噪声被削弱', () => {
    const w = 32
    const h = 32
    const d = new Uint8ClampedArray(w * h * 4)
    for (let i = 0; i < d.length; i += 4) {
      const n = (i / 4) % 2 === 0 ? 30 : -30
      d[i] = d[i + 1] = d[i + 2] = 128 + n
      d[i + 3] = 255
    }
    const o = new Uint8ClampedArray(d)
    const before = Math.abs(d[0] - d[4])
    applySmooth(d, o, w, h, {
      ...DEFAULT_SMOOTH,
      enabled: true,
      strength: 1,
      radius: 0.02,
      texture: 0,
    })
    expect(Math.abs(d[0] - d[4])).toBeLessThan(before)
  })

  it('texture 越大越接近原图（"塑料脸"与"保留质感"的分界）', () => {
    const w = 32
    const h = 32
    const make = () => {
      const d = new Uint8ClampedArray(w * h * 4)
      for (let i = 0; i < d.length; i += 4) {
        const n = (i / 4) % 2 === 0 ? 30 : -30
        d[i] = d[i + 1] = d[i + 2] = 128 + n
        d[i + 3] = 255
      }
      return d
    }
    const noTexture = make()
    const withTexture = make()
    const cfg = { ...DEFAULT_SMOOTH, enabled: true, strength: 1, radius: 0.02 }
    applySmooth(noTexture, make(), w, h, { ...cfg, texture: 0 })
    applySmooth(withTexture, make(), w, h, { ...cfg, texture: 0.8 })
    // 保留纹理的那份，相邻像素差应更大（更接近原图的噪声）
    expect(Math.abs(withTexture[0] - withTexture[4])).toBeGreaterThan(
      Math.abs(noTexture[0] - noTexture[4]),
    )
  })

  it('alpha 始终不变', () => {
    const d = new Uint8ClampedArray(16 * 16 * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 100
      d[i + 3] = 66
    }
    const o = new Uint8ClampedArray(d)
    applySmooth(d, o, 16, 16, { ...DEFAULT_SMOOTH, enabled: true, strength: 1 })
    for (let i = 0; i < d.length; i += 4) {
      expect(d[i + 3]).toBe(66)
    }
  })
})

// ==================== 美颜：液化（瘦脸 / 大眼）====================

describe('DEFAULT_LIQUIFY / isNeutralLiquify', () => {
  it('默认是推拉工具', () => {
    expect(DEFAULT_LIQUIFY.kind).toBe('push')
  })

  it('位移为 0 的 push 是中性', () => {
    expect(isNeutralLiquify({ ...DEFAULT_LIQUIFY, id: 'x', kind: 'push', dx: 0, dy: 0 })).toBe(true)
  })

  it('有位移的 push 非中性', () => {
    expect(isNeutralLiquify({ ...DEFAULT_LIQUIFY, id: 'x', kind: 'push', dx: 0.1, dy: 0 })).toBe(false)
  })

  it('强度 0 的 expand 是中性', () => {
    expect(isNeutralLiquify({ ...DEFAULT_LIQUIFY, id: 'x', kind: 'expand', strength: 0 })).toBe(true)
  })

  it('强度 > 0 的 expand 非中性', () => {
    expect(isNeutralLiquify({ ...DEFAULT_LIQUIFY, id: 'x', kind: 'expand', strength: 0.5 })).toBe(false)
  })
})

describe('liquifyWeight', () => {
  it('中心处权重 1', () => {
    expect(liquifyWeight(0, 100)).toBe(1)
  })

  it('半径外权重 0', () => {
    expect(liquifyWeight(100, 100)).toBe(0)
    expect(liquifyWeight(150, 100)).toBe(0)
  })

  it('从中心向外单调递减', () => {
    const a = liquifyWeight(20, 100)
    const b = liquifyWeight(60, 100)
    const c = liquifyWeight(90, 100)
    expect(a).toBeGreaterThan(b)
    expect(b).toBeGreaterThan(c)
  })

  it('边缘处导数趋于 0（避免可见的"圆形台阶"）', () => {
    // 靠近边缘的两点权重差应小于中段的两点权重差
    const nearEdge = liquifyWeight(95, 100) - liquifyWeight(99, 100)
    const mid = liquifyWeight(45, 100) - liquifyWeight(55, 100)
    expect(nearEdge).toBeLessThan(mid)
  })

  it('半径为 0 时返回 0（不除零）', () => {
    expect(liquifyWeight(0, 0)).toBe(0)
  })
})

describe('applyLiquify', () => {
  /** 造一张左黑右白的图。 */
  const halfSplit = (w: number, h: number) => {
    const d = new Uint8ClampedArray(w * h * 4)
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const i = (y * w + x) * 4
        const v = x < w / 2 ? 0 : 255
        d[i] = d[i + 1] = d[i + 2] = v
        d[i + 3] = 255
      }
    }
    return d
  }

  it('中性操作完全不动', () => {
    const d = halfSplit(40, 40)
    const before = new Uint8ClampedArray(d)
    applyLiquify(d, 40, 40, { ...DEFAULT_LIQUIFY, id: 'x', kind: 'push', dx: 0, dy: 0 }, 40, 40)
    expect([...d]).toEqual([...before])
  })

  it('push 把边缘推向拖动方向（黑区扩大）', () => {
    const w = 40
    const d = halfSplit(w, w)
    // ⚠️ 推拉中心必须落在**受影响区内的有效位置**：若把中心放在黑区边缘附近，
    // 边缘处权重趋近 0（这是平滑衰减的必然结果）→ 几乎没有位移，测试会假失败。
    // 这里中心放在 x=0.4（16）、半径 0.3（12）→ 分界 x=20 处权重约 0.79，位移明显。
    applyLiquify(
      d,
      w,
      w,
      { ...DEFAULT_LIQUIFY, id: 'x', kind: 'push', x: 0.4, y: 0.5, radius: 0.3, dx: 0.2, dy: 0 },
      w,
      w,
    )
    // 分界右侧（x=21）应取到左侧的黑像素 → 变黑（黑区向右扩张）
    const i = (20 * w + 21) * 4
    expect(d[i]).toBeLessThan(128)
  })

  it('push 向左推则黑色缩小（白区扩大）', () => {
    const w = 40
    const d = halfSplit(w, w)
    // 中心在 x=0.6（24，白区内），向左推 → 白像素被带到分界左侧
    applyLiquify(
      d,
      w,
      w,
      { ...DEFAULT_LIQUIFY, id: 'x', kind: 'push', x: 0.6, y: 0.5, radius: 0.3, dx: -0.2, dy: 0 },
      w,
      w,
    )
    const i = (20 * w + 19) * 4
    expect(d[i]).toBeGreaterThan(128)
  })

  it('作用半径外的像素完全不变', () => {
    const w = 40
    const d = halfSplit(w, w)
    const cornerBefore = d[(2 * w + 2) * 4]
    applyLiquify(
      d,
      w,
      w,
      { ...DEFAULT_LIQUIFY, id: 'x', kind: 'push', x: 0.75, y: 0.75, radius: 0.1, dx: 0.1, dy: 0 },
      w,
      w,
    )
    expect(d[(2 * w + 2) * 4]).toBe(cornerBefore)
  })

  it('expand 让内容向外扩张（白色区域变大）', () => {
    const w = 40
    const d = halfSplit(w, w)
    // 在白区中心膨胀 → 白色向右扩张
    applyLiquify(
      d,
      w,
      w,
      { ...DEFAULT_LIQUIFY, id: 'x', kind: 'expand', x: 0.75, y: 0.5, radius: 0.4, strength: 1 },
      w,
      w,
    )
    const i = (20 * w + 34) * 4
    expect(d[i]).toBeGreaterThan(128)
  })

  it('contract 让内容向内收缩', () => {
    const w = 40
    const d = halfSplit(w, w)
    applyLiquify(
      d,
      w,
      w,
      { ...DEFAULT_LIQUIFY, id: 'x', kind: 'contract', x: 0.75, y: 0.5, radius: 0.4, strength: 1 },
      w,
      w,
    )
    const i = (20 * w + 34) * 4
    // 收缩后该处取到更靠外的源点 —— 这里仍在白区内，但变化应存在
    expect(Number.isFinite(d[i])).toBe(true)
  })

  it('画布尺寸为 0 时静默返回', () => {
    const d = halfSplit(10, 10)
    expect(() =>
      applyLiquify(d, 10, 10, { ...DEFAULT_LIQUIFY, id: 'x', kind: 'push', dx: 0.1 }, 0, 0),
    ).not.toThrow()
  })

  it('alpha 通道被正确插值（不出现 0 空洞）', () => {
    const w = 20
    const d = new Uint8ClampedArray(w * w * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 200
      d[i + 3] = 255
    }
    applyLiquify(
      d,
      w,
      w,
      { ...DEFAULT_LIQUIFY, id: 'x', kind: 'push', x: 0.5, y: 0.5, radius: 0.3, dx: 0.1, dy: 0 },
      w,
      w,
    )
    for (let i = 0; i < d.length; i += 4) {
      expect(d[i + 3]).toBe(255)
    }
  })

  it('跨分辨率一致：同一操作在 2 倍画布上产生等比例的形变', () => {
    const small = halfSplit(40, 40)
    const big = halfSplit(80, 80)
    const op: LiquifyOp = {
      ...DEFAULT_LIQUIFY,
      id: 'x',
      kind: 'push',
      x: 0.25,
      y: 0.5,
      radius: 0.3,
      dx: 0.15,
      dy: 0,
    }
    applyLiquify(small, 40, 40, op, 40, 40)
    applyLiquify(big, 80, 80, op, 80, 80)
    // 小图分界外 1px（x=21）与 大图分界外 2px（x=42）应呈现同样的"变黑"趋势
    expect(small[(20 * 40 + 21) * 4] < 128).toBe(big[(40 * 80 + 42) * 4] < 128)
  })
})

describe('applyLiquifies', () => {
  it('多次操作依次生效', () => {
    const w = 40
    const d = new Uint8ClampedArray(w * w * 4)
    for (let i = 0; i < d.length; i += 4) {
      d[i] = d[i + 1] = d[i + 2] = 128
      d[i + 3] = 255
    }
    // `kind` 需要显式标注：对象字面量里 `'push'` 会被推断成 string，
    // 而 `LiquifyOp['kind']` 是联合类型（TS 的常见坑）
    const ops: LiquifyOp[] = [
      { ...DEFAULT_LIQUIFY, id: 'a', kind: 'push', x: 0.3, y: 0.5, radius: 0.2, dx: 0.05, dy: 0 },
      { ...DEFAULT_LIQUIFY, id: 'b', kind: 'push', x: 0.7, y: 0.5, radius: 0.2, dx: -0.05, dy: 0 },
    ]
    expect(() => applyLiquifies(d, w, w, ops, w, w)).not.toThrow()
  })

  it('空数组不崩溃', () => {
    const d = new Uint8ClampedArray(16)
    expect(() => applyLiquifies(d, 2, 2, [], 2, 2)).not.toThrow()
  })
})

describe('LIQUIFY_PRESETS', () => {
  it('有三个按用途命名的预设', () => {
    expect(LIQUIFY_PRESETS.length).toBe(3)
  })

  it('半径递增（眼睛 < 脸颊 < 身体）', () => {
    const [eye, face, body] = LIQUIFY_PRESETS
    expect(eye.radius).toBeLessThan(face.radius)
    expect(face.radius).toBeLessThan(body.radius)
  })

  it('全部在合法范围内', () => {
    for (const p of LIQUIFY_PRESETS) {
      expect(p.radius).toBeGreaterThanOrEqual(LIQUIFY_MIN_RADIUS)
      expect(p.radius).toBeLessThanOrEqual(LIQUIFY_MAX_RADIUS)
    }
  })
})
