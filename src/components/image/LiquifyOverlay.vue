<template>
  <!--
    液化叠层：捕获拖动手势 + 显示笔刷落点。

    # 与涂抹叠层的区别
    涂抹的笔迹效果是"像素运算"，画布上直接能看到结果；液化的效果是
    "坐标变形"，同样由画布渲染管线完成。本层只做两件事：
    ①捕获拖动（起点 + 位移）；②给一个跟随光标的圆圈表示作用范围。

    两者的手势实现相似但不共用：涂抹要"连续补点形成路径"，液化只要
    "起点 + 总位移"（一次拖拽 = 一次变形），抽象成一套反而更难读。
  -->
  <div
    ref="rootRef"
    class="liquify-layer absolute inset-0"
    @mousedown="onDown"
    @mousemove="onHover"
    @mouseleave="brushPos = null"
  >
    <!-- 笔刷落点指示 -->
    <div v-if="brushPos" class="liquify-brush" :style="brushStyle"></div>

    <!-- 拖拽方向提示线（按住时出现，让用户看清推的方向） -->
    <svg v-if="dragLine" class="liquify-arrow absolute inset-0 w-full h-full pointer-events-none">
      <line
        :x1="dragLine.x1"
        :y1="dragLine.y1"
        :x2="dragLine.x2"
        :y2="dragLine.y2"
        stroke="rgba(255,255,255,0.9)"
        stroke-width="1.5"
        stroke-dasharray="4 3"
      />
    </svg>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'LiquifyOverlay' })

import { computed, onUnmounted, ref } from 'vue'
import type { LiquifyKind } from '@/utils/imageOps'

const props = defineProps<{
  kind: LiquifyKind
  /** 作用半径（占画布宽的比例）。 */
  radius: number
  displayW: number
  displayH: number
}>()

const emit = defineEmits<{
  /** 拖动开始（父级创建一条液化操作）。 */
  (e: 'begin', point: { x: number; y: number }): void
  /** 拖动中的实时位移（比例坐标）。 */
  (e: 'move', dx: number, dy: number): void
  /** 拖动结束（写历史）。 */
  (e: 'end'): void
}>()

const rootRef = ref<HTMLDivElement>()
const brushPos = ref<{ x: number; y: number } | null>(null)

/** 拖动状态：起点（比例坐标）+ 起点（显示坐标，画提示线用）。 */
let drag: {
  startRelX: number
  startRelY: number
  startDispX: number
  startDispY: number
} | null = null

const dragLine = ref<{ x1: number; y1: number; x2: number; y2: number } | null>(null)

const brushStyle = computed(() => {
  if (!brushPos.value) {
    return {}
  }
  // 直径 = 2 × 半径；半径是"占画布宽的比例"，乘显示宽得显示像素
  const d = props.radius * props.displayW * 2
  return {
    left: `${brushPos.value.x - d / 2}px`,
    top: `${brushPos.value.y - d / 2}px`,
    width: `${d}px`,
    height: `${d}px`,
  }
})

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
  brushPos.value = toDisplay(e)
}

function onDown(e: MouseEvent) {
  const rel = toRelative(e)
  const disp = toDisplay(e)
  if (!rel || !disp) {
    return
  }
  drag = {
    startRelX: rel.x,
    startRelY: rel.y,
    startDispX: disp.x,
    startDispY: disp.y,
  }
  dragLine.value = { x1: disp.x, y1: disp.y, x2: disp.x, y2: disp.y }
  emit('begin', rel)
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
  e.preventDefault()
}

function onMove(e: MouseEvent) {
  if (!drag) {
    return
  }
  const rel = toRelative(e)
  const disp = toDisplay(e)
  if (!rel || !disp) {
    return
  }
  brushPos.value = disp
  dragLine.value = { x1: drag.startDispX, y1: drag.startDispY, x2: disp.x, y2: disp.y }
  // 位移用**比例**（与半径同一坐标系）—— 重放到导出分辨率时才一致
  emit('move', rel.x - drag.startRelX, rel.y - drag.startRelY)
}

function onUp() {
  if (drag) {
    emit('end')
  }
  drag = null
  dragLine.value = null
  window.removeEventListener('mousemove', onMove)
  window.removeEventListener('mouseup', onUp)
}

onUnmounted(() => {
  window.removeEventListener('mousemove', onMove)
  window.removeEventListener('mouseup', onUp)
})
</script>

<style scoped>
.liquify-layer {
  z-index: 6;
  cursor: crosshair;
}

/*
 * 笔刷落点：白圈 + 深色描边（双层，保证明暗画面上都能看清）。
 * 液化用**虚线**圈与涂抹的实线圈区分 —— 两种工具手感不同，视觉上也该不同。
 */
.liquify-brush {
  position: absolute;
  border-radius: 50%;
  border: 1.5px dashed rgba(255, 255, 255, 0.95);
  box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.55);
  pointer-events: none;
}
</style>