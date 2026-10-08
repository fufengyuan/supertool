/**
 * 拼图（多图合并）组合式函数。
 *
 * # 为什么独立于 useImageEditor
 *
 * 两者是**不同的合成模型**：
 * - 单图编辑：1 张主体 + 背景 + 滤镜 → 输出
 * - 拼图：N 张图 → 按版式排版 → 输出
 *
 * 硬塞进一个模型会引入"主体其实是多张图"的特殊分支，让两边的逻辑都变脏。
 * 分开后各自简单，只在**纯几何层**（`imageOps`）复用 —— 那里的排版计算是
 * 共通的。
 *
 * # 资源管理
 *
 * 每张图登记为独立资源（带自己的尺寸与宽高比），排版时按 `contain` 语义
 * 放进单元格 —— 拼图**不能裁掉用户的内容**（与背景图的 `cover` 语义相反）。
 */

import { ref, shallowRef, computed, onUnmounted, type Ref } from 'vue'
import {
  type CollageConfig,
  type CollageLayout,
  DEFAULT_COLLAGE,
  collageCanvasSize,
  collageSlots,
  fitRect,
  previewSize,
  roundedRectPath,
} from '@/utils/imageOps'
import { decodeToAsset, type ImageDecoder } from './useImageEditor'

/** 拼图中的一张图。 */
export interface CollageItem {
  id: string
  source: CanvasImageSource
  width: number
  height: number
  /** 原始文件名（展示用）。 */
  name: string
}

/** 预设版式（按图片数量推荐可用版式）。 */
export const COLLAGE_LAYOUTS: {
  id: CollageLayout
  label: string
  hint: string
  /** 需要的图片数量（用于提示）。 */
  min: number
  max: number
}[] = [
  { id: 'h', label: '横向并排', hint: '所有图片一行排列', min: 2, max: 8 },
  { id: 'v', label: '纵向堆叠', hint: '所有图片一列排列', min: 2, max: 8 },
  { id: 'grid', label: '2×2 网格', hint: '四宫格', min: 4, max: 4 },
  { id: 'grid3', label: '上一下二', hint: '首张占整宽，下方两张', min: 3, max: 3 },
  { id: 'h3', label: '横向三张', hint: '三列等宽', min: 3, max: 3 },
  { id: 'v3', label: '纵向三张', hint: '三行等高', min: 3, max: 3 },
]

export interface UseCollageOptions {
  canvas: Ref<HTMLCanvasElement | null>
  previewMax?: number
  /** 自定义解码器（测试用，见 useImageEditor 的同名参数）。 */
  decode?: ImageDecoder
}

export function useCollage(opts: UseCollageOptions) {
  const previewMax = opts.previewMax ?? 1400
  const decode = opts.decode ?? decodeToAsset

  const items = shallowRef<CollageItem[]>([])
  const config = ref<CollageConfig>({ ...DEFAULT_COLLAGE })

  let seq = 0

  const count = computed(() => items.value.length)
  const hasImages = computed(() => count.value > 0)

  /** 首张图的宽高比 —— 用来推算画布高度。 */
  const firstAspect = computed(() => {
    const f = items.value[0]
    return f && f.height > 0 ? f.width / f.height : 1
  })

  /** 最终画布尺寸。 */
  const canvasSize = computed(() =>
    collageCanvasSize(config.value.layout, count.value, config.value, firstAspect.value),
  )

  /** 预览尺寸（受限，保证拖动流畅）。 */
  const previewDim = computed(() =>
    previewSize(canvasSize.value.w, canvasSize.value.h, previewMax),
  )

  /**
   * 当前版式实际能容纳的图片数。
   *
   * 用户选 2×2 但只加了 3 张时，应明确提示"还差 1 张"，
   * 而不是静默排出个残缺的网格。
   */
  const layoutCapacity = computed(() => {
    const def = COLLAGE_LAYOUTS.find((l) => l.id === config.value.layout)
    if (!def) {
      return { min: 0, max: 0 }
    }
    // `h`/`v` 不限（由图片数量决定行列）
    if (config.value.layout === 'h' || config.value.layout === 'v') {
      return { min: 2, max: 8 }
    }
    return { min: def.min, max: def.max }
  })

  /** 数量是否满足当前版式。 */
  const countSatisfied = computed(() => {
    const c = count.value
    const { min, max } = layoutCapacity.value
    return c >= min && c <= max
  })

  /** 提示文案（数量不匹配时）。 */
  const countHint = computed(() => {
    if (!hasImages.value) {
      return ''
    }
    const c = count.value
    const { min, max } = layoutCapacity.value
    if (c < min) {
      return `当前版式需要 ${min} 张图，还差 ${min - c} 张`
    }
    if (c > max) {
      return `当前版式最多 ${max} 张，多余的 ${c - max} 张不会显示`
    }
    return ''
  })

  // ============ 图片管理 ============

  /** 添加图片（可多张）。 */
  async function addImages(inputs: (File | Blob | string)[]): Promise<void> {
    const added: CollageItem[] = []
    for (const input of inputs) {
      try {
        const a = await decode(input)
        added.push({
          id: `collage-${++seq}`,
          source: a.source,
          width: a.width,
          height: a.height,
          name: typeof input === 'string' ? nameFromPath(input) : (input as File).name || '图片',
        })
      } catch {
        // 单张解码失败不该中断整批 —— 用户选了 10 张，坏 1 张也要能加进另外 9 张
      }
    }
    if (added.length) {
      items.value = [...items.value, ...added]
      scheduleRender()
    }
  }

  /** 移除指定图片。 */
  function removeImage(id: string): void {
    const target = items.value.find((i) => i.id === id)
    if (target) {
      // 及时释放大图内存
      ;(target.source as ImageBitmap).close?.()
    }
    items.value = items.value.filter((i) => i.id !== id)
    scheduleRender()
  }

  /** 清空全部。 */
  function clear(): void {
    items.value.forEach((i) => (i.source as ImageBitmap).close?.())
    items.value = []
    scheduleRender()
  }

  /** 把某张图前移/后移（调整顺序，首图影响画布宽高比）。 */
  function moveImage(id: string, dir: -1 | 1): void {
    const list = [...items.value]
    const i = list.findIndex((x) => x.id === id)
    const j = i + dir
    if (i < 0 || j < 0 || j >= list.length) {
      return
    }
    ;[list[i], list[j]] = [list[j], list[i]]
    items.value = list
    scheduleRender()
  }

  // ============ 配置 ============

  function setConfig(patch: Partial<CollageConfig>): void {
    config.value = { ...config.value, ...patch }
    scheduleRender()
  }

  function setLayout(layout: CollageLayout): void {
    setConfig({ layout })
  }

  // ============ 渲染 ============

  let rafId = 0

  function scheduleRender(): void {
    if (rafId) {
      return
    }
    rafId = requestAnimationFrame(() => {
      rafId = 0
      render()
    })
  }

  /**
   * 合成到指定画布。
   *
   * 绘制顺序：底色 → 逐格裁剪（圆角）→ 按 contain 居中绘制。
   *
   * ⚠️ 每格都要 `save/clip/restore`：不裁剪的话圆角无效，
   * 且图片会溢出到相邻格子上。
   */
  function composeTo(canvas: HTMLCanvasElement, targetW: number, targetH: number): void {
    const list = items.value
    if (list.length === 0 || targetW <= 0 || targetH <= 0) {
      return
    }
    canvas.width = targetW
    canvas.height = targetH
    const ctx = canvas.getContext('2d')
    if (!ctx) {
      return
    }

    const cfg = config.value
    const scale = targetW / canvasSize.value.w

    ctx.clearRect(0, 0, targetW, targetH)
    ctx.save()
    ctx.scale(scale, scale)

    // 1) 底色（拼图通常要白底，否则导出 PNG 时间隔是透明的）
    ctx.fillStyle = cfg.background
    ctx.fillRect(0, 0, canvasSize.value.w, canvasSize.value.h)

    // 2) 逐格绘制
    const slots = collageSlots(
      cfg.layout,
      list.length,
      canvasSize.value.w,
      canvasSize.value.h,
      cfg,
    )
    for (const slot of slots) {
      const item = list[slot.index]
      if (!item) {
        continue
      }
      const { x, y, w, h } = slot.rect
      if (w <= 0 || h <= 0) {
        continue
      }

      ctx.save()
      roundedRectPath(ctx, x, y, w, h, cfg.radius)
      ctx.clip()

      // contain：完整显示内容。拼图**不能裁掉用户的照片**
      // （与背景图的 cover 语义相反 —— 那里宁可裁掉也要铺满）
      const r = fitRect(item.width, item.height, w, h, 'contain')
      ctx.drawImage(item.source, x + r.x, y + r.y, r.w, r.h)
      ctx.restore()
    }

    ctx.restore()
  }

  function render(): void {
    const canvas = opts.canvas.value
    if (!canvas) {
      return
    }
    const { w, h } = previewDim.value
    if (w <= 0 || h <= 0) {
      canvas.getContext('2d')?.clearRect(0, 0, canvas.width, canvas.height)
      return
    }
    composeTo(canvas, w, h)
  }

  /** 导出全分辨率 PNG。 */
  async function exportBlob(type = 'image/png', quality = 0.92): Promise<Blob> {
    if (!hasImages.value) {
      throw new Error('没有可导出的图片')
    }
    const off = document.createElement('canvas')
    composeTo(off, canvasSize.value.w, canvasSize.value.h)
    const blob: Blob | null = await new Promise((r) => off.toBlob(r, type, quality))
    if (!blob) {
      throw new Error('图片编码失败')
    }
    return blob
  }

  onUnmounted(() => {
    if (rafId) {
      cancelAnimationFrame(rafId)
    }
    // 释放所有大图；不这么做的话反复进页面会持续占内存
    items.value.forEach((i) => (i.source as ImageBitmap).close?.())
  })

  return {
    // 状态
    items,
    config,
    count,
    hasImages,
    canvasSize,
    previewDim,
    layoutCapacity,
    countSatisfied,
    countHint,
    // 操作
    addImages,
    removeImage,
    moveImage,
    clear,
    setConfig,
    setLayout,
    // 渲染
    render,
    scheduleRender,
    exportBlob,
  }
}

/** 从路径取文件名。 */
function nameFromPath(p: string): string {
  return p.replace(/\\/g, '/').split('/').pop() || '图片'
}
