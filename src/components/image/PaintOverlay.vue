<template>
  <!--
    涂抹叠层：画笔 / 马赛克 / 模糊 / 局部调整的**输入捕获层**。

    # 为什么这一层反过来"不画东西"
    笔迹的实际效果是**像素运算**，只能画在画布上（已由编辑器的渲染管线完成）。
    本层只做两件事：①捕获鼠标路径；②给用户一个"笔刷落点"的实时指示
    （跟随光标画一个圈，让人知道笔有多大）。

    用户看到的是「画布上已经有笔迹效果 + 一个跟随的笔刷轮廓」——
    这与专业涂抹工具的手感一致（效果即时可见，笔刷只是个指示器）。
  -->
  <div
    ref="rootRef"
    class="paint-layer absolute inset-0"
    :class="{ 'paint-region': mode === 'region' }"
    @mousedown="onDown"
    @mousemove="onHover"
    @mouseleave="brushPos = null"
  >
    <!-- 笔刷落点指示（画笔/马赛克/模糊） -->
    <div
      v-if="brushPos && mode !== 'region'"
      class="paint-brush"
      :style="brushStyle"
    ></div>

    <!-- 区域框（局部调整） -->
    <template v-if="mode === 'region'">
      <div class="paint-shade" :style="shadeTop"></div>
      <div class="paint-shade" :style="shadeBottom"></div>
      <div class="paint-shade" :style="shadeLeft"></div>
      <div class="paint-shade" :style="shadeRight"></div>
      <div
        class="paint-region-box"
        :style="regionStyle"
        @mousedown.stop="startRegionDrag($event, 'move')"
      >
        <div
          v-for="h in REGION_HANDLES"
          :key="h.id"
          class="paint-region-handle"
          :style="h.style"
          :data-handle="h.id"
          @mousedown.stop="startRegionDrag($event, h.id)"
        ></div>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'PaintOverlay' })

import { computed, onUnmounted, ref } from 'vue'
import { type Rect, type StrokePoint, densifyPoints } from '@/utils/imageOps'

const props = defineProps<{
  mode: 'brush' | 'mosaic' | 'blur' | 'region'
  /** 笔刷半径（画布宽的比例）。 */
  brushSize: number
  /** 画布显示尺寸（像素）。 */
  displayW: number
  displayH: number
  /** 区域框（比例坐标）。 */
  region: Rect
  /** 已有笔迹的点（比例坐标）—— 用于「继续涂抹同一笔」时的补点 */
  currentPoints: StrokePoint[]
}>()

const emit = defineEmits<{
  /** 一次涂抹开始（父级据此创建笔迹）。 */
  (e: 'begin'): void
  /** 涂抹过程中的点（比例坐标）。 */
  (e: 'points', pts: StrokePoint[]): void
  /** 涂抹结束（写历史）。 */
  (e: 'end'): void
  /** 区域框变更。 */
  (e: 'region', rect: Rect): void
  /** 区域框拖动中的实时更新（不写历史）。 */
  (e: 'region-live', rect: Rect): void
}>()

const rootRef = ref<HTMLDivElement>()

/** 笔刷光标位置（显示坐标）。null = 光标不在画布上。 */
const brushPos = ref<{ x: number; y: number } | null>(null)

/** 是否正在涂抹。 */
let painting = false

/** 最后一次送出的点（用于计算是否需要补点）。 */
let lastPoint: StrokePoint | null = null

const brushStyle = computed(() => {
  if (!brushPos.value) {
    return {}
  }
  // 直径 = 2 × 半径；半径是"占画布宽的比例"，乘显示宽得显示像素
  const d = props.brushSize * props.displayW * 2
  return {
    left: `${brushPos.value.x - d / 2}px`,
    top: `${brushPos.value.y - d / 2}px`,
    width: `${d}px`,
    height: `${d}px`,
  }
})

/** 相对叠层的比例坐标（0..1）。 */
function toRelative(e: MouseEvent): { x: number; y: number } | null {
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect || rect.width <= 0 || rect.height <= 0) {
    return null
  }
  return {
    x: (e.clientX - rect.left) / rect.width,
    y: (e.clientY - rect.top) / rect.height,
  }
}

function toDisplay(e: MouseEvent): { x: number; y: number } | null {
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect) {
    return null
  }
  return { x: e.clientX - rect.left, y: e.clientY - rect.top }
}

function onHover(e: MouseEvent) {
  if (props.mode === 'region') {
    return
  }
  brushPos.value = toDisplay(e)
}

function onDown(e: MouseEvent) {
  if (props.mode === 'region') {
    // 区域模式：点空白处把框移到该点附近
    const p = toRelative(e)
    if (!p) {
      return
    }
    const size = 0.4
    emit('region', {
      x: Math.max(0, Math.min(1 - size, p.x - size / 2)),
      y: Math.max(0, Math.min(1 - size, p.y - size / 2)),
      w: size,
      h: size,
    })
    return
  }

  const p = toRelative(e)
  if (!p) {
    return
  }
  painting = true
  lastPoint = p
  emit('begin')
  emit('points', [p])
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
  e.preventDefault()
}

function onMove(e: MouseEvent) {
  if (!painting) {
    return
  }
  const p = toRelative(e)
  if (!p) {
    return
  }
  brushPos.value = toDisplay(e)

  // 补点：鼠标事件的采样是离散的，快速划动时相邻采样可能隔很远。
  // 不插值会画成一串断续的圆点而不是连续的线。
  const seg = lastPoint ? [lastPoint, p] : [p]
  const dense = densifyPoints(seg, (props.brushSize * props.displayW) / 3, props.displayW, props.displayH)
  // densifyPoints 会把起点也算进去 —— 起点已经送过了，去掉
  const fresh = dense.slice(seg.length >= 2 ? 1 : 0)
  lastPoint = p
  if (fresh.length) {
    emit('points', fresh)
  }
}

function onUp() {
  if (painting) {
    emit('end')
  }
  painting = false
  lastPoint = null
  window.removeEventListener('mousemove', onMove)
  window.removeEventListener('mouseup', onUp)
}

// ============ 区域框拖拽 ============

const REGION_HANDLES = [
  { id: 'nw', x: 0, y: 0, cursor: 'nwse-resize' },
  { id: 'n', x: 0.5, y: 0, cursor: 'ns-resize' },
  { id: 'ne', x: 1, y: 0, cursor: 'nesw-resize' },
  { id: 'w', x: 0, y: 0.5, cursor: 'ew-resize' },
  { id: 'e', x: 1, y: 0.5, cursor: 'ew-resize' },
  { id: 'sw', x: 0, y: 1, cursor: 'nesw-resize' },
  { id: 's', x: 0.5, y: 1, cursor: 'ns-resize' },
  { id: 'se', x: 1, y: 1, cursor: 'nwse-resize' },
].map((h) => ({
  id: h.id,
  style: {
    left: `calc(${h.x * 100}% - 5px)`,
    top: `calc(${h.y * 100}% - 5px)`,
    cursor: h.cursor,
  },
}))

let regionDrag: {
  handle: string
  startX: number
  startY: number
  startRect: Rect
} | null = null

const r = computed(() => props.region)

const regionStyle = computed(() => ({
  left: `${r.value.x * 100}%`,
  top: `${r.value.y * 100}%`,
  width: `${r.value.w * 100}%`,
  height: `${r.value.h * 100}%`,
}))

const shadeTop = computed(() => ({ left: '0', top: '0', width: '100%', height: `${r.value.y * 100}%` }))
const shadeBottom = computed(() => ({
  left: '0',
  top: `${(r.value.y + r.value.h) * 100}%`,
  width: '100%',
  bottom: '0',
}))
const shadeLeft = computed(() => ({
  left: '0',
  top: `${r.value.y * 100}%`,
  width: `${r.value.x * 100}%`,
  height: `${r.value.h * 100}%`,
}))
const shadeRight = computed(() => ({
  left: `${(r.value.x + r.value.w) * 100}%`,
  top: `${r.value.y * 100}%`,
  right: '0',
  height: `${r.value.h * 100}%`,
}))

function startRegionDrag(e: MouseEvent, handle: string) {
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect) {
    return
  }
  regionDrag = { handle, startX: e.clientX, startY: e.clientY, startRect: { ...r.value } }
  window.addEventListener('mousemove', onRegionMove)
  window.addEventListener('mouseup', onRegionUp)
  e.preventDefault()
}

function onRegionMove(e: MouseEvent) {
  const rect = rootRef.value?.getBoundingClientRect()
  if (!regionDrag || !rect || rect.width <= 0 || rect.height <= 0) {
    return
  }
  const dx = (e.clientX - regionDrag.startX) / rect.width
  const dy = (e.clientY - regionDrag.startY) / rect.height
  const s = regionDrag.startRect
  let next: Rect

  if (regionDrag.handle === 'move') {
    next = { x: s.x + dx, y: s.y + dy, w: s.w, h: s.h }
  } else {
    let { x, y, w, h } = s
    const MIN = 0.02
    if (regionDrag.handle.includes('w')) {
      const nx = Math.min(x + dx, x + w - MIN)
      w = x + w - nx
      x = nx
    }
    if (regionDrag.handle.includes('e')) {
      w = Math.max(MIN, w + dx)
    }
    if (regionDrag.handle.includes('n')) {
      const ny = Math.min(y + dy, y + h - MIN)
      h = y + h - ny
      y = ny
    }
    if (regionDrag.handle.includes('s')) {
      h = Math.max(MIN, h + dy)
    }
    next = { x, y, w, h }
  }

  // 夹回画布内
  const w = Math.max(0.02, Math.min(1, next.w))
  const h = Math.max(0.02, Math.min(1, next.h))
  emit('region-live', {
    x: Math.max(0, Math.min(1 - w, next.x)),
    y: Math.max(0, Math.min(1 - h, next.y)),
    w,
    h,
  })
}

function onRegionUp() {
  if (regionDrag) {
    emit('region', { ...r.value })
  }
  regionDrag = null
  window.removeEventListener('mousemove', onRegionMove)
  window.removeEventListener('mouseup', onRegionUp)
}

onUnmounted(() => {
  window.removeEventListener('mousemove', onMove)
  window.removeEventListener('mouseup', onUp)
  window.removeEventListener('mousemove', onRegionMove)
  window.removeEventListener('mouseup', onRegionUp)
})
</script>

<style scoped>
.paint-layer {
  /* 覆盖画布，接收涂抹手势 */
  z-index: 6;
  cursor: crosshair;
}

/* 区域模式下光标是"移动"语义 */
.paint-region {
  cursor: default;
}

/*
 * 笔刷落点指示：白圈 + 深色描边。
 * 双层描边（白内黑外）是为了在明暗画面上都能看清 —— 单色圈在浅色区域会消失。
 */
.paint-brush {
  position: absolute;
  border-radius: 50%;
  border: 1.5px solid rgba(255, 255, 255, 0.95);
  box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.6) inset, 0 0 0 1px rgba(0, 0, 0, 0.6);
  pointer-events: none;
}

.paint-shade {
  position: absolute;
  background: rgba(0, 0, 0, 0.45);
  pointer-events: none;
}

.paint-region-box {
  position: absolute;
  border: 1.5px solid rgba(255, 255, 255, 0.95);
  box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35);
  cursor: move;
  box-sizing: border-box;
}

.paint-region-handle {
  position: absolute;
  width: 10px;
  height: 10px;
  background: #fff;
  border: 1.5px solid rgba(0, 0, 0, 0.4);
  border-radius: 2px;
  box-sizing: border-box;
}
</style>
