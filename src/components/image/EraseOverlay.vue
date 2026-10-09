<template>
  <!--
    消除涂抹叠层：捕获鼠标路径并**实时画出半透明蒙版预览**。

    # 与 PaintOverlay 的关键区别：这里要"看见蒙版"

    涂抹类工具（画笔/马赛克）的效果由编辑器画布直接呈现，叠层只需给个
    笔刷轮廓。但消除不一样 —— 用户涂的是"待会要被 AI 覆盖掉的区域"，
    画面上还没有任何变化。**必须让用户看见自己涂了哪里**，否则无从下手。

    所以这里用一层 canvas 实时画涂抹轨迹（红色半透明），它同时就是要传给
    LaMa 的蒙版来源（提交时把这个 canvas 导出成灰度图）。
  -->
  <div
    ref="rootRef"
    class="erase-layer absolute inset-0 cursor-crosshair"
    @mousedown="onDown"
    @mousemove="onHover"
    @mouseleave="brushPos = null"
  >
    <canvas ref="maskRef" class="erase-canvas"></canvas>

    <!-- 笔刷落点指示 -->
    <div v-if="brushPos" class="erase-brush" :style="brushStyle"></div>

    <!-- 空状态提示 -->
    <div v-if="!hasStrokes" class="erase-hint pointer-events-none">
      在要消除的物体上涂抹
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'EraseOverlay' })

import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { type StrokePoint, densifyPoints } from '@/utils/imageOps'

const props = defineProps<{
  /** 笔刷半径（画布宽的比例）。 */
  brushSize: number
  /** 画布显示尺寸（像素）。 */
  displayW: number
  displayH: number
  /** 清空信号：数值变化时清掉已涂内容（父级用它实现"重新涂抹"）。 */
  clearToken: number
}>()

const emit = defineEmits<{
  /** 涂抹内容变化（用于父级判断"有没有涂"）。 */
  (e: 'change', hasContent: boolean): void
}>()

const rootRef = ref<HTMLDivElement>()
const maskRef = ref<HTMLCanvasElement>()

/** 笔刷光标位置（显示坐标）。 */
const brushPos = ref<{ x: number; y: number } | null>(null)
/** 是否已涂过（控制提示文案）。 */
const hasStrokes = ref(false)

let painting = false
let lastPoint: StrokePoint | null = null

const brushStyle = computed(() => {
  if (!brushPos.value) {
    return {}
  }
  const d = props.brushSize * props.displayW * 2
  return {
    left: `${brushPos.value.x - d / 2}px`,
    top: `${brushPos.value.y - d / 2}px`,
    width: `${d}px`,
    height: `${d}px`,
  }
})

/**
 * 让 canvas 的**像素尺寸**与显示尺寸一致。
 *
 * ⚠️ 不能只设 CSS 尺寸：那样 canvas 内部仍是默认 300×150，画上去的东西
 * 会被拉伸变形，导出的蒙版也会错位。必须设 `width`/`height` 属性。
 */
function syncCanvasSize() {
  const c = maskRef.value
  if (!c || props.displayW <= 0 || props.displayH <= 0) {
    return
  }
  const w = Math.round(props.displayW)
  const h = Math.round(props.displayH)
  if (c.width === w && c.height === h) {
    return
  }
  // 尺寸变化会清空内容 —— 先备份再还原，避免拖窗口时涂的东西消失
  let backup: ImageData | null = null
  if (c.width > 0 && c.height > 0 && hasStrokes.value) {
    try {
      backup = c.getContext('2d')!.getImageData(0, 0, c.width, c.height)
    } catch {
      backup = null
    }
  }
  c.width = w
  c.height = h
  const ctx = c.getContext('2d')!
  ctx.lineCap = 'round'
  ctx.lineJoin = 'round'
  ctx.strokeStyle = 'rgba(239, 68, 68, 0.55)'
  if (backup) {
    // 用临时画布缩放还原（直接 putImageData 不支持缩放）
    const tmp = document.createElement('canvas')
    tmp.width = backup.width
    tmp.height = backup.height
    tmp.getContext('2d')!.putImageData(backup, 0, 0)
    ctx.drawImage(tmp, 0, 0, w, h)
  }
}

onMounted(() => {
  syncCanvasSize()
  window.addEventListener('resize', syncCanvasSize)
})

onUnmounted(() => {
  window.removeEventListener('resize', syncCanvasSize)
  window.removeEventListener('mousemove', onMove)
  window.removeEventListener('mouseup', onUp)
})

watch(() => [props.displayW, props.displayH], syncCanvasSize)

/** 清空已涂内容。 */
watch(() => props.clearToken, () => {
  const c = maskRef.value
  if (!c) {
    return
  }
  c.getContext('2d')!.clearRect(0, 0, c.width, c.height)
  hasStrokes.value = false
  emit('change', false)
})

function toDisplay(e: MouseEvent): { x: number; y: number } | null {
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect) {
    return null
  }
  return { x: e.clientX - rect.left, y: e.clientY - rect.top }
}

function onHover(e: MouseEvent) {
  brushPos.value = toDisplay(e)
}

/** 画一段（显示坐标）。 */
function paintSegment(from: { x: number; y: number } | null, to: { x: number; y: number }) {
  const ctx = maskRef.value?.getContext('2d')
  if (!ctx) {
    return
  }
  ctx.lineWidth = props.brushSize * props.displayW * 2
  ctx.beginPath()
  if (from) {
    ctx.moveTo(from.x, from.y)
  } else {
    ctx.moveTo(to.x, to.y)
  }
  ctx.lineTo(to.x, to.y)
  ctx.stroke()
}

function onDown(e: MouseEvent) {
  const p = toDisplay(e)
  if (!p) {
    return
  }
  painting = true
  lastPoint = p
  paintSegment(null, p)
  hasStrokes.value = true
  emit('change', true)
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
  e.preventDefault()
}

function onMove(e: MouseEvent) {
  if (!painting) {
    return
  }
  const p = toDisplay(e)
  if (!p) {
    return
  }
  brushPos.value = p

  // 补点：鼠标事件离散，快速划动会画成断续圆点
  if (lastPoint) {
    const dx = p.x - lastPoint.x
    const dy = p.y - lastPoint.y
    const dist = Math.hypot(dx, dy)
    const step = Math.max(1, (props.brushSize * props.displayW) / 3)
    const n = Math.ceil(dist / step)
    for (let i = 1; i <= n; i++) {
      const t = i / n
      paintSegment(lastPoint, { x: lastPoint.x + dx * t, y: lastPoint.y + dy * t })
    }
  } else {
    paintSegment(null, p)
  }
  lastPoint = p
}

function onUp() {
  painting = false
  lastPoint = null
  window.removeEventListener('mousemove', onMove)
  window.removeEventListener('mouseup', onUp)
}

/** 是否有涂抹内容。 */
function hasContent(): boolean {
  return hasStrokes.value
}

/**
 * 导出蒙版为灰度 PNG 的 base64（白=待消除区域，黑=保留）。
 *
 * # 为什么要"灰度 + 二值化"

 * 叠层上画的是半透明红色（为了让人看清），但模型要的是明确的 0/1 蒙版。
 * 这里读像素后按 alpha 阈值二值化：alpha > 25 视为"涂到了"。
 * 阈值不能取 0 —— 抗锯齿边缘会产生极低的 alpha，全算进去会让蒙版
 * 比用户实际涂的大一圈。
 */
function exportMask(): string {
  const c = maskRef.value
  if (!c) {
    return ''
  }
  const out = document.createElement('canvas')
  out.width = c.width
  out.height = c.height
  const octx = out.getContext('2d')!
  const src = c.getContext('2d')!.getImageData(0, 0, c.width, c.height)
  const dst = octx.createImageData(c.width, c.height)
  for (let i = 0; i < src.data.length; i += 4) {
    const on = src.data[i + 3] > 25
    const v = on ? 255 : 0
    dst.data[i] = v
    dst.data[i + 1] = v
    dst.data[i + 2] = v
    dst.data[i + 3] = 255
  }
  octx.putImageData(dst, 0, 0)
  return out.toDataURL('image/png')
}

/** 清空（父级也可通过 clearToken 触发）。 */
function clear() {
  const c = maskRef.value
  if (c) {
    c.getContext('2d')!.clearRect(0, 0, c.width, c.height)
  }
  hasStrokes.value = false
  emit('change', false)
}

defineExpose({ exportMask, hasContent, clear })
</script>

<style scoped>
.erase-layer {
  touch-action: none;
}
.erase-canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}
.erase-brush {
  position: absolute;
  border: 2px solid rgba(239, 68, 68, 0.9);
  border-radius: 50%;
  pointer-events: none;
  box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.6);
}
.erase-hint {
  position: absolute;
  left: 50%;
  bottom: 12px;
  transform: translateX(-50%);
  font-size: 11px;
  padding: 4px 10px;
  border-radius: 6px;
  background: rgba(0, 0, 0, 0.55);
  color: #fff;
  white-space: nowrap;
}
</style>