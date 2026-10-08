/**
 * 图像编辑器核心（组合式函数）。
 *
 * # 设计要点
 *
 * ## 1. 状态与资源分离
 *
 * 编辑状态（背景配置、几何变换、元素图层）里**只存资源 id，不存图片元素**。
 * 图片元素（`HTMLImageElement` / `ImageBitmap`）放在独立的资源表里。
 *
 * 为什么：撤销/重做要对状态做**快照**。若状态里含 DOM 元素，快照会持有
 * 元素引用（内存泄漏），且无法深拷贝比较。只存 id 后，快照就是纯数据。
 *
 * ## 2. 单画布而非多图层树
 *
 * 这里用"一次绘制按固定顺序合成"：
 *
 * ```
 * 清空 → 背景 → 主体（带变换）→ 元素图层（水印在前、贴纸/文字在后）
 * ```
 *
 * 元素图层是**数组**（z-order = 数组顺序），但不需要真正的图层树 ——
 * 那会带来混合模式、分组、蒙版等一整套复杂度，与本工具的定位不符。
 *
 * ## 3. 预览与导出分离分辨率
 *
 * 预览限制在 `previewSize` 上限内（保证拖动流畅），导出用**原始全分辨率**。
 * 两者共用同一个 `composeTo()`，所以所见即所得。
 *
 * ## 4. 渲染节流
 *
 * 用 `requestAnimationFrame` 合并同一帧内的多次状态变更 —— 拖动元素时
 * 每秒可能触发上百次变更，逐次重绘会掉帧。
 */

import { ref, shallowRef, computed, onUnmounted, type Ref } from 'vue'
import {
  type AssetId,
  type ImageAsset,
  type ImageTransform,
  type BackgroundConfig,
  type FilterConfig,
  type WatermarkConfig,
  type CropConfig,
  type ExportConfig,
  type OverlayElement,
  IDENTITY_TRANSFORM,
  DEFAULT_BACKGROUND,
  NEUTRAL_FILTER,
  DEFAULT_WATERMARK,
  DEFAULT_CROP,
  DEFAULT_EXPORT,
  cropRectToPixels,
  exportSize,
  formatToMime,
  drawWatermark,
  isNeutralFilter,
  applyColorFilters,
  applySharpen,
  drawBackground,
  drawTransformed,
  drawOverlays,
  outputSizeFor,
  previewSize,
} from '@/utils/imageOps'

/** 可快照的编辑状态（**只含纯数据**，见文件头说明）。 */
export interface EditorState {
  transform: ImageTransform
  background: BackgroundConfig
  filters: FilterConfig
  watermark: WatermarkConfig
  crop: CropConfig
  /**
   * 元素图层（文字 / 贴纸），数组顺序即 z-order。
   *
   * ⚠️ 快照时必须**深拷每个元素**：浅拷会让所有历史共享同一批元素对象，
   * 撤销时改一个就改了全部（裁剪框踩过同样的坑，极难发现）。
   */
  elements: OverlayElement[]
}

/** 撤销栈上限。 */
const MAX_HISTORY = 50

/** 默认预览上限（像素）。 */
const DEFAULT_PREVIEW_MAX = 1600

function initialState(): EditorState {
  return {
    transform: { ...IDENTITY_TRANSFORM },
    background: { ...DEFAULT_BACKGROUND },
    filters: { ...NEUTRAL_FILTER },
    watermark: { ...DEFAULT_WATERMARK },
    // 裁剪框是嵌套对象，必须深拷一层 —— 浅拷贝会让所有快照共享同一个 rect，
    // 撤销/重做时改一个就改了全部（这类 bug 极难发现）
    crop: { ...DEFAULT_CROP, rect: { ...DEFAULT_CROP.rect } },
    elements: [],
  }
}

function cloneState(s: EditorState): EditorState {
  return {
    transform: { ...s.transform },
    background: { ...s.background },
    filters: { ...s.filters },
    watermark: { ...s.watermark },
    crop: { ...s.crop, rect: { ...s.crop.rect } },
    elements: s.elements.map((e) => ({ ...e })),
  }
}

/** 解码结果：可绘制源 + 尺寸。 */
export interface DecodedAsset {
  source: CanvasImageSource
  width: number
  height: number
}

/** 解码器：把输入转成可绘制资源。 */
export type ImageDecoder = (input: File | Blob | string) => Promise<DecodedAsset>

export interface UseImageEditorOptions {
  /** 预览画布。未挂载前 render 是空操作。 */
  canvas: Ref<HTMLCanvasElement | null>
  /** 预览边长上限（像素）。 */
  previewMax?: number
  /**
   * 自定义解码器。
   *
   * 默认用浏览器 API 解码。留出这个口子有两个用途：
   * 1. **测试**：jsdom 无法解码图片（`Image` 不会触发 load、
   *    没有 `createImageBitmap`），不注入假解码器就无法验证"载入后"的行为；
   * 2. **扩展**：将来接入非浏览器解码（如调用后端解 RAW）时可替换。
   */
  decode?: ImageDecoder
}

export function useImageEditor(opts: UseImageEditorOptions) {
  const previewMax = opts.previewMax ?? DEFAULT_PREVIEW_MAX
  // 解码器：可注入（见 UseImageEditorOptions.decode 说明）
  const decode = opts.decode ?? decodeToAsset

  // ============ 资源表 ============

  /**
   * 资源表：id → 图片。
   *
   * 用 `shallowRef` + Map：图片元素本身不需要响应式（它是绘制输入而非渲染数据），
   * 深层响应式反而会给 DOM 元素加代理，既浪费又可能触发意外行为。
   */
  const assets = shallowRef(new Map<AssetId, ImageAsset>())
  let assetSeq = 0

  /** 主体图资源 id。 */
  const sourceAssetId = ref<AssetId | null>(null)

  function registerAsset(source: CanvasImageSource, width: number, height: number): AssetId {
    const id = `asset-${++assetSeq}`
    const next = new Map(assets.value)
    next.set(id, { id, source, width, height })
    assets.value = next
    return id
  }

  /** 按 id 取资源（供绘制函数回调）。 */
  const resolveAsset = (id: AssetId | null): ImageAsset | undefined =>
    id ? assets.value.get(id) : undefined

  // ============ 状态 ============

  const state = ref<EditorState>(initialState())

  /** 主体图原始尺寸（用于计算输出尺寸）。 */
  const sourceSize = ref({ w: 0, h: 0 })

  /** 变换后的完整尺寸（未裁剪）。 */
  const transformedSize = computed(() =>
    outputSizeFor(sourceSize.value.w, sourceSize.value.h, state.value.transform),
  )

  /** 当前输出尺寸（应用变换 + 裁剪后）。 */
  const outputSize = computed(() => {
    const full = transformedSize.value
    const c = state.value.crop
    if (!c.enabled) {
      return full
    }
    const px = cropRectToPixels(c.rect, full.w, full.h)
    return { w: px.w, h: px.h }
  })

  /** 预览渲染尺寸。 */
  const previewDim = computed(() => previewSize(outputSize.value.w, outputSize.value.h, previewMax))

  const hasImage = computed(() => sourceAssetId.value !== null)

  // ============ 撤销 / 重做 ============

  const undoStack = shallowRef<EditorState[]>([])
  const redoStack = shallowRef<EditorState[]>([])

  const canUndo = computed(() => undoStack.value.length > 0)
  const canRedo = computed(() => redoStack.value.length > 0)

  /**
   * 提交一次变更（**会写入撤销栈**）。
   *
   * `mutate` 直接修改 `state.value`；函数返回后自动把**变更前**的快照压栈。
   * 调用方无需手动管理快照 —— 这是最容易出错的地方（漏压栈 = 该步无法撤销）。
   *
   * ⚠️ 只在**用户完成一次操作**时调用（如滑块 `change` 而非 `input`）。
   * 拖动过程中连续提交会把撤销栈灌满无意义的中间态。
   */
  function commit(mutate: (s: EditorState) => void): void {
    const before = cloneState(state.value)
    const draft = cloneState(state.value)
    mutate(draft)

    // 无实际变化则不产生历史（避免"点一下没改也算一步"）
    if (JSON.stringify(before) === JSON.stringify(draft)) {
      return
    }

    state.value = draft
    const stack = [...undoStack.value, before]
    // 超出上限时丢弃最旧的
    undoStack.value = stack.length > MAX_HISTORY ? stack.slice(stack.length - MAX_HISTORY) : stack
    // 新操作让"重做"失效（标准编辑器语义）
    redoStack.value = []
    scheduleRender()
  }

  /**
   * 立即设置状态（**不写入撤销栈**）。
   *
   * 用于"连续拖动中的实时预览"：`input` 事件高频触发，每次都压栈会让撤销栈爆炸。
   * 用户松手（`mouseup`）时再用 `commit` 提交最终值。
   */
  function setLive(mutate: (s: EditorState) => void): void {
    const draft = cloneState(state.value)
    mutate(draft)
    state.value = draft
    scheduleRender()
  }

  function undo(): void {
    const stack = undoStack.value
    if (stack.length === 0) {
      return
    }
    const prev = stack[stack.length - 1]
    redoStack.value = [...redoStack.value, cloneState(state.value)]
    undoStack.value = stack.slice(0, -1)
    state.value = prev
    scheduleRender()
  }

  function redo(): void {
    const stack = redoStack.value
    if (stack.length === 0) {
      return
    }
    const next = stack[stack.length - 1]
    undoStack.value = [...undoStack.value, cloneState(state.value)]
    redoStack.value = stack.slice(0, -1)
    state.value = next
    scheduleRender()
  }

  // ============ 渲染 ============

  let rafId = 0

  /** 合并同一帧内的多次变更（见文件头"渲染节流"）。 */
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
   * 测量文本宽度。
   *
   * 用**临时离屏画布**而不是预览画布：预览画布的 ctx 正处在绘制流程中间
   * （有 translate/rotate 变换与 globalAlpha），拿它 measure 会被变换影响。
   * 离屏画布同时服务于预览与导出，且可缓存复用。
   */
  let measureCtx: CanvasRenderingContext2D | null = null
  const measureText = (font: string, text: string): number => {
    if (!measureCtx) {
      const c = document.createElement('canvas')
      measureCtx = c.getContext('2d')
    }
    if (!measureCtx) {
      // 无 canvas 实现（jsdom）：按字号估算，保证元素仍有合理尺寸
      const size = parseFloat(/ (\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? '16')
      return text.length * size * 0.6
    }
    measureCtx.font = font
    return measureCtx.measureText(text).width
  }

  /**
   * 把当前状态合成到指定 canvas（预览与导出共用）。
   *
   * `targetW/targetH` 是**输出**尺寸，与源图尺寸无关 —— 变换后宽高可能互换，
   * 且导出可能用更高的分辨率。
   */
  function composeTo(canvas: HTMLCanvasElement, targetW: number, targetH: number): void {
    const asset = resolveAsset(sourceAssetId.value)
    if (!asset || targetW <= 0 || targetH <= 0) {
      return
    }
    canvas.width = targetW
    canvas.height = targetH
    const ctx = canvas.getContext('2d')
    if (!ctx) {
      // jsdom 等环境没有 2d 上下文实现。这里**静默返回**而不是抛错：
      // 绘制失败不该让"载入图片"这类操作整体失败（尺寸与状态仍然有效）。
      return
    }

    // 每次绘制前清空：不这么做的话，切换背景类型时旧内容会残留
    // （尤其"图片背景 → 透明背景"时，会看到上一次的背景图还在）
    ctx.clearRect(0, 0, targetW, targetH)

    // 缩放：预览时按比例缩小；导出时 scale = 1
    const scale = targetW / outputSize.value.w
    ctx.save()
    ctx.scale(scale, scale)

    const fullW = transformedSize.value.w
    const fullH = transformedSize.value.h
    const logicalW = outputSize.value.w
    const logicalH = outputSize.value.h

    // 裁剪：**平移到裁剪区的左上角**，让原图整体左移/上移即可，
    // 不需要给每个绘制函数传裁剪参数 —— 它们仍按"完整画面"的坐标绘制，
    // 平移让可视区域恰好落在裁剪框内。
    //
    // 为什么不用 clip：clip 会裁掉溢出，但我们本来就要让内容移出视野，
    // 平移更直接，且不改变各绘制函数的坐标约定。
    if (state.value.crop.enabled) {
      const px = cropRectToPixels(state.value.crop.rect, fullW, fullH)
      ctx.translate(-px.x, -px.y)
    }

    // 1) 背景（按**完整画面**尺寸，否则裁剪后背景会缩水到裁剪区大小）
    drawBackground(ctx, fullW, fullH, state.value.background, resolveAsset)

    // 2) 主体（带旋转/翻转）
    drawTransformed(ctx, asset, fullW, fullH, state.value.transform)

    // 3) 水印（**在变换内**，这样它跟随画面被裁剪，
    //    且位置相对于完整画面而非裁剪区 —— 与"水印贴在照片上"的直觉一致）
    drawWatermark(ctx, fullW, fullH, state.value.watermark, resolveAsset)

    // 4) 元素图层（文字/贴纸）。同样在变换内 → 跟随裁剪，
    //    且尺寸按 `fullW` 换算，保证与"贴在被裁区域外"的内容比例一致。
    drawOverlays(ctx, state.value.elements, fullW, fullH, measureText)

    ctx.restore()

    // 5) 滤镜（像素级）
    //
    // ⚠️ 必须在 `ctx.restore()` **之后**做：像素读写用的是**设备像素**坐标，
    // 若在 scale 变换生效期间调用 getImageData，取到的区域会按逻辑坐标
    // 去索引物理像素 —— 缩放不是 1 时直接错位（预览缩小后滤镜只作用在左上角）。
    //
    // 同理它也必须在元素绘制**之后**：滤镜作用于"整张成片"，
    // 用户加水印/文字就是希望它们一起被调色（与水印「不被调色」的定位不同）。
    applyFilters(ctx, targetW, targetH)

    // 供调试/校验：把实际使用的逻辑尺寸记录下来（避免 TS 未使用变量告警）
    void logicalW
    void logicalH
  }

  /**
   * 对已绘制内容应用滤镜（就地读写像素）。
   *
   * 无滤镜时**完全跳过**：`getImageData` + `putImageData` 在大图上要搬运上千万
   * 像素，无谓地做一遍会明显拖慢拖动与导出。
   */
  function applyFilters(ctx: CanvasRenderingContext2D, w: number, h: number): void {
    const f = state.value.filters
    if (isNeutralFilter(f) || w <= 0 || h <= 0) {
      return
    }
    let img: ImageData
    try {
      img = ctx.getImageData(0, 0, w, h)
    } catch {
      // 画布被跨域图片污染时 getImageData 会抛 SecurityError。
      // 静默跳过滤镜而不是让整个渲染失败 —— 用户至少还能看到未加滤镜的画面。
      return
    }
    applyColorFilters(img.data, f)
    if (f.sharpen > 0) {
      applySharpen(img.data, w, h, f.sharpen)
    }
    ctx.putImageData(img, 0, 0)
  }

  /** 重绘预览画布。 */
  function render(): void {
    const canvas = opts.canvas.value
    if (!canvas) {
      return
    }
    const { w, h } = previewDim.value
    if (w <= 0 || h <= 0) {
      // 无图时清空，避免残留上一张图
      const ctx = canvas.getContext('2d')
      ctx?.clearRect(0, 0, canvas.width, canvas.height)
      return
    }
    composeTo(canvas, w, h)
  }

  // ============ 载入 / 重置 ============

  /**
   * 载入一张图作为主体。
   *
   * 接受任意可解码的源（File / Blob / URL 字符串）。用 `createImageBitmap`
   * 优先（可指定解码参数、不占 DOM），失败回退 `<img>`（兼容老 WebView）。
   */
  async function loadImage(input: File | Blob | string): Promise<void> {
    const asset = await decode(input)
    sourceAssetId.value = registerAsset(asset.source, asset.width, asset.height)
    sourceSize.value = { w: asset.width, h: asset.height }
    // 换图后清空历史：旧历史里的操作对新图没有意义，
    // 保留会让用户"撤销到一半变成另一张图的配置"
    undoStack.value = []
    redoStack.value = []
    state.value = initialState()
    scheduleRender()
  }

  /** 重置编辑状态（保留原图与元素图层之外的所有效果）。 */
  function reset(): void {
    commit((s) => {
      s.transform = { ...IDENTITY_TRANSFORM }
      s.background = { ...DEFAULT_BACKGROUND }
    })
  }

  /**
   * 清空当前图片（保留资源表，仅取消主体引用并复位状态）。
   *
   * 为什么不直接删资源：撤销栈里的历史可能还引用着它们；等 `dispose()`
   * 统一释放更安全，代价只是内存晚一点回收。
   */
  function clearImage(): void {
    sourceAssetId.value = null
    sourceSize.value = { w: 0, h: 0 }
    undoStack.value = []
    redoStack.value = []
    state.value = initialState()
    scheduleRender()
  }

  /**
   * 把一张**辅助图**（背景图 / 水印图）登记为资源，返回 id。
   *
   * 两者逻辑相同：都不作为主体参与变换，只是被某个配置按 id 引用。
   * 合并成一个方法避免重复；保留两个名字是为了调用点语义清晰。
   */
  async function loadAuxImage(input: File | Blob | string): Promise<AssetId> {
    const asset = await decode(input)
    return registerAsset(asset.source, asset.width, asset.height)
  }

  /** 释放所有资源（组件卸载时调用，避免持有大图）。 */
  function dispose(): void {
    assets.value.forEach((a) => {
      // ImageBitmap 需要显式关闭；HTMLImageElement 无需处理
      const src = a.source as ImageBitmap
      src.close?.()
    })
    assets.value = new Map()
  }

  // ============ 元素图层（文字 / 贴纸）============

  /** 元素 id 序号。 */
  let overlaySeq = 0

  /** 新增一个元素，返回它的 id（供父级立即选中）。 */
  function addElement(el: Omit<OverlayElement, 'id'>): string {
    const id = `overlay-${++overlaySeq}`
    commit((s) => {
      s.elements = [...s.elements, { ...el, id }]
    })
    return id
  }

  /** 更新元素的若干字段（写历史）。 */
  function updateElement(id: string, patch: Partial<OverlayElement>): void {
    commit((s) => {
      s.elements = s.elements.map((e) => (e.id === id ? { ...e, ...patch } : e))
    })
  }

  /** 删除元素。 */
  function removeElement(id: string): void {
    commit((s) => {
      s.elements = s.elements.filter((e) => e.id !== id)
    })
  }

  /** 调整层级（`dir = 1` 上移一层即往后排，`-1` 下移）。 */
  function moveElement(id: string, dir: -1 | 1): void {
    commit((s) => {
      const i = s.elements.findIndex((e) => e.id === id)
      const j = i + dir
      if (i < 0 || j < 0 || j >= s.elements.length) {
        return
      }
      const next = [...s.elements]
      ;[next[i], next[j]] = [next[j], next[i]]
      s.elements = next
    })
  }

  // ============ 导出 ============

  /**
   * 导出为 Blob（**全分辨率**）。
   *
   * 用独立的离屏 canvas：不能复用预览画布 —— 那会把它改成高分辨率，
   * 界面上的预览立刻变大，而且后续 render 又要改回来（闪烁）。
   */
  async function exportBlob(cfg: ExportConfig = DEFAULT_EXPORT): Promise<Blob> {
    const base = outputSize.value
    if (!hasImage.value || base.w <= 0 || base.h <= 0) {
      throw new Error('没有可导出的图片')
    }
    // 用户可指定输出宽度（高度等比推算），否则用画布原始尺寸
    const { w, h } = exportSize(base.w, base.h, cfg.width)

    const off = document.createElement('canvas')
    composeTo(off, w, h)
    const blob: Blob | null = await new Promise((resolve) =>
      off.toBlob(resolve, formatToMime(cfg.format), cfg.quality),
    )
    if (!blob) {
      throw new Error('图片编码失败')
    }
    return blob
  }

  onUnmounted(() => {
    if (rafId) {
      cancelAnimationFrame(rafId)
    }
    dispose()
  })

  return {
    // 状态
    state,
    sourceSize,
    outputSize,
    transformedSize,
    previewDim,
    hasImage,
    // 资源
    loadImage,
    loadBackgroundImage: loadAuxImage,
    loadWatermarkImage: loadAuxImage,
    clearImage,
    // 编辑
    commit,
    setLive,
    reset,
    // 历史
    undo,
    redo,
    canUndo,
    canRedo,
    // 元素图层
    addElement,
    updateElement,
    removeElement,
    moveElement,
    // 渲染 / 导出
    render,
    scheduleRender,
    measureText,
    exportBlob,
  }
}

/**
 * 把任意输入解码成可绘制资源。
 *
 * 优先 `createImageBitmap`：不占用 DOM、解码后即可用、且支持 `close()` 及时
 * 释放内存（大图很重要）。失败回退 `<img>` + objectURL，覆盖老 WebView。
 */
export async function decodeToAsset(
  input: File | Blob | string,
): Promise<{ source: CanvasImageSource; width: number; height: number }> {
  // 1) 优先 ImageBitmap
  if (typeof createImageBitmap === 'function' && typeof input !== 'string') {
    try {
      const bmp = await createImageBitmap(input)
      return { source: bmp, width: bmp.width, height: bmp.height }
    } catch {
      // 某些格式（如部分 WebView 的 webp）可能失败，落到 <img> 路径
    }
  }

  // 2) 回退：<img> / objectURL
  const url = typeof input === 'string' ? input : URL.createObjectURL(input)
  const revoke = typeof input !== 'string'
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image()
      // 跨域图片若不带 CORS 头，绘制到 canvas 会污染画布导致导出失败。
      // 桌面端走 asset 协议（同源），Web 端走 data URL / blob，均不受影响。
      el.crossOrigin = 'anonymous'
      el.onload = () => resolve(el)
      el.onerror = () => reject(new Error('图片解码失败'))
      el.src = url
    })
    return { source: img, width: img.naturalWidth, height: img.naturalHeight }
  } finally {
    if (revoke) {
      // 已在 onload 后拿到元素，可以安全释放 objectURL
      URL.revokeObjectURL(url)
    }
  }
}
