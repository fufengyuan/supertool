<script setup lang="ts">
/**
 * 远程控制画面组件。
 *
 * 用 `<canvas>` 渲染引擎推来的帧。选 canvas 而不是 `<video>` 或 `<img>`：
 * 帧是裸 BGRA 像素，没有容器格式，`putImageData` 是最直接的路径。
 *
 * 缩放策略：canvas 的**内部尺寸**永远等于对端真实分辨率（1:1 像素），
 * **显示尺寸**由外层 CSS 决定（`object-fit: contain` 的效果用 width/height 算式模拟）。
 * 这样鼠标坐标换算只需一次线性映射：`对端坐标 = (鼠标本端坐标 / 显示尺寸) * 内部尺寸`。
 *
 * 不使用 `canvas.style` 的 `object-fit`，因为 canvas 不支持它，必须自己算。
 */

import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import type { RdFrame } from '../services/remoteDesktop'
import { bgraToRgbaBytewise, bgraToRgbaInto } from '../services/remoteDesktop'

const props = defineProps<{
  /**
   * 1:1 原始像素模式。
   *
   * 为什么要有它：把 1920×1080 缩到容器里显示，无论采样多好都是**有损**的，
   * 小字和细线一定变软。用户说的「糊」里有一部分只能靠不缩放解决——
   * 用原始像素显示，容器出现滚动条，1 个对端像素正好对 1 个屏幕像素。
   */
  oneToOne?: boolean
}>()

const canvasRef = ref<HTMLCanvasElement | null>(null)
const containerRef = ref<HTMLDivElement | null>(null)

/** 对端真实分辨率（帧头里的 width/height）。 */
const frameSize = ref({ width: 0, height: 0 })
/**
 * 当前显示器的原点（全局桌面坐标）。
 *
 * 引擎在 `rd:displays` 里给 `(id, x, y, width, height)`，`x/y` 是这个显示器
 * 在多屏桌面里的左上角。鼠标坐标必须加上它，否则连副屏时会落到主屏上。
 */
const origin = ref({ x: 0, y: 0 })
/** 当前帧序号，仅用于界面显示「接收中」。 */
const frameCount = ref(0)
/** 最近一次帧的接收时间，用来判断是否卡住。 */
const lastFrameAt = ref(0)
/**
 * 帧率诊断：每 5 秒把实测帧率与单帧渲染耗时写进日志。
 *
 * 为什么必须有：用户报「卡顿」时，可能是**对端编码跟不上**（帧率本身就只有 3fps），
 * 也可能是**本端渲染太重**（帧率 30 但主线程被拷贝吃满）。两者修法完全不同，
 * 没有这条日志就只能靠猜——上一轮就是这么走弯路的。
 * 频率很低（5s 一行），不会自己造成卡顿。
 */
const FPS_WINDOW_MS = 5000
let fpsWindowStart = 0
let fpsWindowFrames = 0
let drawCostMsTotal = 0

/** 离屏 canvas 做 BGRA→RGBA 转换，避免每次分配新数组。 */
const scratch = shallowRef<{ canvas: HTMLCanvasElement; ctx: CanvasRenderingContext2D; image: ImageData } | null>(null)

/** 容器可用尺寸，由 ResizeObserver 更新。 */
const boxSize = ref({ width: 0, height: 0 })

let observer: ResizeObserver | null = null

function ensureScratch(width: number, height: number) {
  const s = scratch.value
  if (s && s.canvas.width === width && s.canvas.height === height) return s
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const ctx = canvas.getContext('2d', { willReadFrequently: false })
  if (!ctx) return null
  const image = ctx.createImageData(width, height)
  const next = { canvas, ctx, image }
  scratch.value = next
  return next
}

/**
 * 渲染一帧。
 *
 * 父组件应在 `RdSession` 的 `onFrame` 里调用它。本组件不自己订阅事件，
 * 因为一个会话可能被多个视图复用（比如全屏 + 缩略图）。
 */
function pushFrame(frame: RdFrame) {
  const canvas = canvasRef.value
  if (!canvas) return
  const { width, height } = frame
  if (width <= 0 || height <= 0) return

  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width
    canvas.height = height
    frameSize.value = { width, height }
    // 尺寸变了，离屏缓冲也要重建
    scratch.value = null
  }

  const s = ensureScratch(width, height)
  if (!s) return

  const t0 = performance.now()
  // 直接转进 ImageData 的底层缓冲：省掉「先建临时数组、再 set 拷一遍」的
  // 每帧 8.3MB 拷贝（1080p）。见 bgraToRgbaInto 的性能表。
  const target = s.image.data as Uint8ClampedArray
  if (!bgraToRgbaInto(frame.bgra, target)) {
    bgraToRgbaBytewise(frame.bgra, target)
  }
  s.ctx.putImageData(s.image, 0, 0, 0, 0, width, height)

  const ctx = canvas.getContext('2d')
  if (!ctx) return
  ctx.drawImage(s.canvas, 0, 0)
  const cost = performance.now() - t0

  frameCount.value += 1
  lastFrameAt.value = Date.now()

  // 帧率与渲染耗时统计（5 秒一次，见 FPS_WINDOW_MS 的说明）。
  fpsWindowFrames += 1
  drawCostMsTotal += cost
  const now = performance.now()
  if (fpsWindowStart === 0) fpsWindowStart = now
  if (now - fpsWindowStart >= FPS_WINDOW_MS) {
    const seconds = (now - fpsWindowStart) / 1000
    const fps = fpsWindowFrames / seconds
    const avgDraw = drawCostMsTotal / fpsWindowFrames
    console.log(
      `[rd] 帧率 ${fps.toFixed(1)}fps (${width}x${height})，单帧渲染 ${avgDraw.toFixed(2)}ms`,
    )
    fpsWindowStart = now
    fpsWindowFrames = 0
    drawCostMsTotal = 0
  }
}

/** 清空画面（会话结束时用）。 */
function clear() {
  const canvas = canvasRef.value
  if (!canvas) return
  const ctx = canvas.getContext('2d')
  if (ctx) ctx.clearRect(0, 0, canvas.width, canvas.height)
  frameCount.value = 0
  frameSize.value = { width: 0, height: 0 }
}

/**
 * 画面在容器内的实际显示矩形（含 letterbox 留白）。
 *
 * 用「等比缩放塞进容器」：取宽高两个方向的缩放比，取小的那个。
 */
const fitted = computed(() => {
  const { width: fw, height: fh } = frameSize.value
  const { width: bw, height: bh } = boxSize.value
  if (fw <= 0 || fh <= 0 || bw <= 0 || bh <= 0) {
    return { width: 0, height: 0, scale: 0, left: 0, top: 0 }
  }
  // 1:1 模式：不做等比缩放，按原始像素铺开（容器负责滚动）。
  // 缩放比固定为 1，鼠标换算因此退化成「视口偏移 + 原点」，没有取整误差。
  if (props.oneToOne) {
    return { width: fw, height: fh, scale: 1, left: 0, top: 0 }
  }
  const scale = Math.min(bw / fw, bh / fh)
  const width = Math.round(fw * scale)
  const height = Math.round(fh * scale)
  return {
    width,
    height,
    scale,
    left: Math.round((bw - width) / 2),
    top: Math.round((bh - height) / 2),
  }
})

/**
 * 把本端鼠标事件坐标换算成对端屏幕坐标。
 *
 * `clientX/clientY` 是相对视口的，这里用 canvas 的 bounding rect 做基准，
 * 再扣除 letterbox 留白，最后除以缩放比。
 *
 * **坐标系是全局桌面坐标，不是单显示器局部坐标。**
 * 已核实：`send_mouse` 把 x/y 原样送到对端（`ui_session_interface.rs:1239-1300`
 * 除滚轮外不做换算），macOS 侧 `mouse_move_to_impl` 直接把它们当 `CGPoint` 用
 * （`libs/enigo/src/macos/macos_impl.rs:566`），即多屏拼接后的桌面坐标。
 *
 * 所以必须加上当前显示器的原点偏移 `origin`，否则连副屏时鼠标会落在主屏上。
 * `origin` 来自引擎 `on_displays` 给的 `(id, x, y, width, height)`。
 *
 * 返回值 clamp 到对端画面范围内，避免越界点击（引擎侧会丢弃越界事件，但早点 clamp
 * 可以让「鼠标停在边缘」的手感更稳）。
 */
function toPeerCoords(clientX: number, clientY: number): { x: number; y: number } | null {
  const canvas = canvasRef.value
  const { width: fw, height: fh } = frameSize.value
  if (!canvas || fw <= 0 || fh <= 0) return null
  const rect = canvas.getBoundingClientRect()
  const relX = clientX - rect.left
  const relY = clientY - rect.top
  const scale = fitted.value.scale
  if (scale <= 0) return null
  // 帧内坐标（相对该显示器左上角）
  const localX = Math.round(relX / scale)
  const localY = Math.round(relY / scale)
  if (localX < 0 || localY < 0 || localX > fw || localY > fh) return null
  // 转成全局桌面坐标
  return { x: localX + origin.value.x, y: localY + origin.value.y }
}

onBeforeUnmount(() => {
  observer?.disconnect()
  observer = null
  scratch.value = null
})

watch(containerRef, (el) => {
  observer?.disconnect()
  if (!el) return
  observer = new ResizeObserver((entries) => {
    const entry = entries[0]
    if (!entry) return
    boxSize.value = {
      width: Math.round(entry.contentRect.width),
      height: Math.round(entry.contentRect.height),
    }
  })
  observer.observe(el)
  boxSize.value = {
    width: Math.round(el.clientWidth),
    height: Math.round(el.clientHeight),
  }
})

/** 父组件切换显示器时告诉画布该屏的原点，鼠标换算要用。 */
function setDisplayOrigin(x: number, y: number) {
  origin.value = { x, y }
}

defineExpose({
  pushFrame,
  clear,
  toPeerCoords,
  frameSize,
  frameCount,
  lastFrameAt,
  setDisplayOrigin,
  /** 当前缩放比（显示尺寸 / 对端真实尺寸）。底栏角标用它告诉用户"不是 1:1"。 */
  scale: computed(() => fitted.value.scale),
})
</script>

<template>
  <div ref="containerRef" class="rd-canvas-shell" :class="{ 'rd-canvas-shell-scroll': oneToOne }">
    <canvas
      ref="canvasRef"
      class="rd-canvas"
      :style="{
        width: fitted.width ? `${fitted.width}px` : '100%',
        height: fitted.height ? `${fitted.height}px` : '100%',
        left: `${fitted.left}px`,
        top: `${fitted.top}px`,
      }"
    ></canvas>
  </div>
</template>

<style scoped>
.rd-canvas-shell {
  position: relative;
  width: 100%;
  height: 100%;
  overflow: hidden;
  background: #0b1220;
}

/* 1:1 模式：画面比容器大时允许滚动，而不是缩到容器里。
   滚动容器不能是 canvas 自己（absolute 定位），所以由外壳负责滚动。 */
.rd-canvas-shell-scroll {
  overflow: auto;
  display: block;
}

/* 1:1 模式下 canvas 参与文档流，否则外层滚动容器量不到它的尺寸。 */
.rd-canvas-shell-scroll .rd-canvas {
  position: static;
}

.rd-canvas {
  position: absolute;
  /* 缩小显示时必须平滑插值。
     原先是 `crisp-edges`（最近邻），那是放大用的采样方式：1920×1080 的画面缩进容器
     显示到 63% 时，最近邻会直接抽掉像素，产生锯齿和发糊——用户报的「糊」有一半是这个。
     正常情况下（auto）缩小时浏览器用双线性/三线性，边缘和文字都更稳。
     1:1 模式下没有缩放，auto 也不会引入模糊。 */
  image-rendering: auto;
  display: block;
}
</style>
