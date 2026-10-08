import { describe, it, expect } from 'vitest'
import {
  outputSizeFor,
  fitRect,
  gradientEndpoints,
  previewSize,
  IDENTITY_TRANSFORM,
  DEFAULT_BACKGROUND,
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