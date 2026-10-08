<template>
  <!--
    裁剪框叠加层。
    用**绝对定位覆盖在画布上**，坐标全部换算成比例（0..1），
    这样画布显示尺寸变化时不需要重新计算。
  -->
  <div
    ref="rootRef"
    class="crop-overlay absolute inset-0 select-none"
    @mousedown="onRootMouseDown"
  >
    <!-- 四块遮罩：压暗裁剪区之外的画面 -->
    <div class="crop-shade" :style="shadeTop"></div>
    <div class="crop-shade" :style="shadeBottom"></div>
    <div class="crop-shade" :style="shadeLeft"></div>
    <div class="crop-shade" :style="shadeRight"></div>

    <!-- 裁剪框 -->
    <div class="crop-box" :style="boxStyle" @mousedown.stop="onBoxMouseDown">
      <!-- 三分线：辅助构图 -->
      <div class="crop-grid"><i></i><i></i><i></i><i></i></div>

      <!-- 八个手柄 -->
      <div
        v-for="h in HANDLES"
        :key="h.id"
        class="crop-handle"
        :style="h.style"
        :data-handle="h.id"
        @mousedown.stop="onHandleMouseDown($event, h.id)"
      ></div>
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'CropOverlay' })

import { computed, onUnmounted, ref } from 'vue'
import {
  type CropRect,
  type CropConfig,
  clampCropRect,
  applyAspectToCrop,
} from '@/utils/imageOps'

const props = defineProps<{
  crop: CropConfig
  /** 画布在页面上的实际显示尺寸（像素）。 */
  displayW: number
  displayH: number
  /** 画布原始尺寸（用于换算固定比例）。 */
  canvasW: number
  canvasH: number
}>()

const emit = defineEmits<{
  /** 拖动中的实时更新（不写历史）。 */
  (e: 'live', rect: CropRect): void
  /** 拖动结束（写历史）。 */
  (e: 'commit', rect: CropRect): void
}>()

const rootRef = ref<HTMLDivElement>()

/**
 * 拖动状态。
 *
 * 用**比例**记录起点，而不是像素 —— 拖动过程中若容器尺寸变化
 * （如侧栏展开），比例坐标仍然正确。
 */
let drag: {
  mode: 'move' | 'handle'
  handle?: string
  startX: number
  startY: number
  startRect: CropRect
} | null = null

const r = computed(() => props.crop.rect)

/** 比例 → 显示像素。 */
const px = (v: number, total: number) => v * total
const pw = () => px(r.value.x, props.displayW)
const ph = () => px(r.value.y, props.displayH)
const pwidth = () => px(r.value.w, props.displayW)
const pheight = () => px(r.value.h, props.displayH)

const boxStyle = computed(() => ({
  left: `${pw()}px`,
  top: `${ph()}px`,
  width: `${pwidth()}px`,
  height: `${pheight()}px`,
}))

/** 四块遮罩的位置。用百分比便于随容器缩放。 */
const shadeTop = computed(() => ({
  left: '0', top: '0', width: '100%',
  height: `${r.value.y * 100}%`,
}))
const shadeBottom = computed(() => ({
  left: '0', top: `${(r.value.y + r.value.h) * 100}%`, width: '100%',
  bottom: '0',
}))
const shadeLeft = computed(() => ({
  left: '0', top: `${r.value.y * 100}%`,
  width: `${r.value.x * 100}%`, height: `${r.value.h * 100}%`,
}))
const shadeRight = computed(() => ({
  left: `${(r.value.x + r.value.w) * 100}%`, top: `${r.value.y * 100}%`,
  right: '0', height: `${r.value.h * 100}%`,
}))

/** 八个手柄（四角 + 四边中点）。 */
const HANDLES = computed(() =>
  [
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
  })),
)

function onRootMouseDown(e: MouseEvent) {
  // 点空白处：把裁剪框移到该点附近（以点击处为中心重建一个小框），
  // 比"没反应"更符合直觉。
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect || props.displayW <= 0) {
    return
  }
  const x = (e.clientX - rect.left) / rect.width
  const y = (e.clientY - rect.top) / rect.height

  const size = 0.5
  let next: CropRect = { x: x - size / 2, y: y - size / 2, w: size, h: size }
  if (props.crop.aspect && props.canvasW > 0) {
    next = applyAspectToCrop(next, props.crop.aspect, props.canvasW / props.canvasH)
  }
  emit('commit', clampCropRect(next))
}

function onBoxMouseDown(e: MouseEvent) {
  startDrag('move', e)
}

function onHandleMouseDown(e: MouseEvent, id: string) {
  startDrag('handle', e, id)
}

function startDrag(mode: 'move' | 'handle', e: MouseEvent, handle?: string) {
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect || props.displayW <= 0) {
    return
  }
  drag = {
    mode,
    handle,
    startX: e.clientX,
    startY: e.clientY,
    startRect: { ...r.value },
  }
  window.addEventListener('mousemove', onMouseMove)
  window.addEventListener('mouseup', onMouseUp)
  e.preventDefault()
}

function onMouseMove(e: MouseEvent) {
  if (!drag) {
    return
  }
  const el = rootRef.value
  if (!el) {
    return
  }
  const box = el.getBoundingClientRect()
  if (box.width <= 0 || box.height <= 0) {
    return
  }
  // 位移换算成比例
  const dx = (e.clientX - drag.startX) / box.width
  const dy = (e.clientY - drag.startY) / box.height
  const s = drag.startRect

  let next: CropRect
  if (drag.mode === 'move') {
    next = { x: s.x + dx, y: s.y + dy, w: s.w, h: s.h }
  } else {
    next = resizeByHandle(s, drag.handle!, dx, dy)
  }

  // 固定比例时重新贴合
  if (props.crop.aspect && props.canvasW > 0) {
    next = applyAspectToCrop(next, props.crop.aspect, props.canvasW / props.canvasH)
  }
  emit('live', clampCropRect(next))
}

function onMouseUp() {
  if (drag) {
    // 松手时提交最终值（写历史）
    emit('commit', { ...r.value })
  }
  drag = null
  window.removeEventListener('mousemove', onMouseMove)
  window.removeEventListener('mouseup', onMouseUp)
}

/**
 * 按手柄调整尺寸。
 *
 * 每个手柄只影响它对应的边（`n` 只动上边等）。**对角固定**是裁剪框的
 * 通用手感：拖右下角时左上角不动。
 */
function resizeByHandle(s: CropRect, handle: string, dx: number, dy: number): CropRect {
  let { x, y, w, h } = s
  // 最小尺寸：2% 避免框被拖没（拖到 0 就无法再拖回来）
  const MIN = 0.02

  if (handle.includes('w')) {
    const nx = Math.min(x + dx, x + w - MIN)
    w = x + w - nx
    x = nx
  }
  if (handle.includes('e')) {
    w = Math.max(MIN, w + dx)
  }
  if (handle.includes('n')) {
    const ny = Math.min(y + dy, y + h - MIN)
    h = y + h - ny
    y = ny
  }
  if (handle.includes('s')) {
    h = Math.max(MIN, h + dy)
  }
  return { x, y, w, h }
}

/** 键盘：方向键微调。 */
function onKeydown(e: KeyboardEvent) {
  const step = e.shiftKey ? 0.02 : 0.005
  const cur = { ...r.value }
  switch (e.key) {
    case 'ArrowLeft': cur.x -= step; break
    case 'ArrowRight': cur.x += step; break
    case 'ArrowUp': cur.y -= step; break
    case 'ArrowDown': cur.y += step; break
    default: return
  }
  e.preventDefault()
  emit('commit', clampCropRect(cur))
}

window.addEventListener('keydown', onKeydown)

onUnmounted(() => {
  window.removeEventListener('mousemove', onMouseMove)
  window.removeEventListener('mouseup', onMouseUp)
  window.removeEventListener('keydown', onKeydown)
})
</script>

<style scoped>
.crop-overlay {
  /* 覆盖在画布上但要能接收鼠标事件 */
  cursor: crosshair;
  z-index: 10;
}

/* 裁剪区外的压暗。用半透明黑而不是纯色，
   让用户仍能看见被裁掉的内容（便于判断裁剪是否合适）。 */
.crop-shade {
  position: absolute;
  background: rgba(0, 0, 0, 0.45);
  pointer-events: none;
}

.crop-box {
  position: absolute;
  border: 1.5px solid rgba(255, 255, 255, 0.95);
  box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35);
  cursor: move;
  box-sizing: border-box;
}

/* 三分线：构图辅助，比单纯的空框更有用 */
.crop-grid {
  position: absolute;
  inset: 0;
  pointer-events: none;
}
.crop-grid i {
  position: absolute;
  background: rgba(255, 255, 255, 0.35);
}
.crop-grid i:nth-child(1) { left: 33.33%; top: 0; width: 1px; height: 100%; }
.crop-grid i:nth-child(2) { left: 66.66%; top: 0; width: 1px; height: 100%; }
.crop-grid i:nth-child(3) { top: 33.33%; left: 0; height: 1px; width: 100%; }
.crop-grid i:nth-child(4) { top: 66.66%; left: 0; height: 1px; width: 100%; }

.crop-handle {
  position: absolute;
  width: 10px;
  height: 10px;
  background: #fff;
  border: 1.5px solid rgba(0, 0, 0, 0.4);
  border-radius: 2px;
  box-sizing: border-box;
}
</style>