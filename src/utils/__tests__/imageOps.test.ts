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
