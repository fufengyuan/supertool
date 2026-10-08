<template>
  <!--
    元素编辑叠层。
    覆盖在画布之上，为每个元素画一个「选择框 + 手柄」，并处理拖拽/缩放/旋转。

    # 为什么用 DOM 而不是画在 canvas 上
    canvas 里画手柄需要自己做命中测试与光标切换，且无法用 CSS 做 hover 反馈。
    DOM 手柄天然有 cursor、:hover、transform，代码量少一个数量级。
    canvas 只负责画"内容"，DOM 只负责画"操作器" —— 职责清晰。
  -->
  <div ref="rootRef" class="overlay-layer absolute inset-0" @mousedown.self="onBackdropDown">
    <div
      v-for="el in elements"
      :key="el.id"
      class="ov-box"
      :class="{ 'ov-box-active': el.id === selectedId }"
      :style="boxStyle(el)"
      @mousedown.stop="onBoxDown($event, el)"
    >
      <!-- 旋转手柄：挂在顶边中点上方 -->
      <div
        v-if="el.id === selectedId"
        class="ov-handle ov-rotate"
        title="拖动旋转（按住 Shift 吸附 15°）"
        @mousedown.stop="startRotate($event, el)"
      >
        <SvgIcon name="refresh" size="9" />
      </div>

      <!-- 缩放手柄：四角。以中心为基准等比缩放 -->
      <template v-if="el.id === selectedId">
        <div
          v-for="c in CORNERS"
          :key="c"
          class="ov-handle ov-scale"
          :class="`ov-c-${c}`"
          :data-corner="c"
          @mousedown.stop="startScale($event, el, c)"
        ></div>
      </template>
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'OverlayLayer' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed, onUnmounted, ref } from 'vue'
import {
  type OverlayElement,
  clampOverlayPos,
  clampOverlayWidth,
  normalizeAngle,
  overlayBox,
} from '@/utils/imageOps'

const props = defineProps<{
  elements: OverlayElement[]
  selectedId: string | null
  /** 画布显示尺寸（像素）。比例坐标 → 显示坐标靠它换算。 */
  displayW: number
  displayH: number
  /** 测量回调（来自编辑器，保证与绘制使用同一套度量）。 */
  measure: (font: string, text: string) => number
}>()

const emit = defineEmits<{
  /** 选中某个元素（点空白传 null）。 */
  (e: 'select', id: string | null): void
  /** 拖动中的实时更新（不写历史）。 */
  (e: 'live', id: string, patch: Partial<OverlayElement>): void
  /** 一次操作结束（写历史）。 */
  (e: 'commit', id: string, patch: Partial<OverlayElement>): void
}>()

const rootRef = ref<HTMLDivElement>()

const CORNERS = ['nw', 'ne', 'sw', 'se'] as const

/**
 * 把元素的比例坐标换算成**显示**坐标。
 *
 * 元素的尺寸是"占画布宽的比例"，所以像素换算一律以 `displayW` 为基准；
 * 位置则分别用 `displayW`/`displayH`（两者在预览里通常不等）。
 * 这里用 box 的计算结果直接线性缩放，避免两套公式不一致。
 */
function boxStyle(el: OverlayElement) {
  // 用 1×1 的"单位画布"算比例，再乘显示尺寸 —— 结果与真实画布一致
  const box = overlayBox(el, 1, 1, unitMeasure)
  return {
    left: `${box.x * props.displayW}px`,
    top: `${box.y * props.displayH}px`,
    width: `${box.w * props.displayW}px`,
    height: `${box.h * props.displayH}px`,
    transform: `rotate(${el.rotation}deg)`,
  }
}

/**
 * 单位画布下的测量。
 *
 * 直接调 props.measure 会得到"按真实画布宽度算出的像素宽"，而我们需要的是
 * **比例宽**。所以按 `fontSize`（它本身就是比例）构造字体再测 —— 字号为 0.08
 * 时测出的宽度就是"占画布宽的 8% 字号的文本宽度"，正是需要的量。
 */
function unitMeasure(font: string, text: string): number {
  return props.measure(font, text)
}

/** 元素中心在显示坐标下的位置。 */
function centerOf(el: OverlayElement): { x: number; y: number } {
  return { x: el.x * props.displayW, y: el.y * props.displayH }
}

// ============ 拖拽 ============

type Drag =
  | { mode: 'move'; id: string; startX: number; startY: number; startPx: number; startPy: number }
  | { mode: 'scale'; id: string; cx: number; cy: number; startDist: number; startW: number }
  | { mode: 'rotate'; id: string; cx: number; cy: number; startAngle: number; startRot: number }

let drag: Drag | null = null
/** 最后一次的实时 patch —— mouseup 时用它提交（避免再读一遍最新 DOM）。 */
let lastPatch: Partial<OverlayElement> | null = null

function onBoxDown(e: MouseEvent, el: OverlayElement) {
  emit('select', el.id)
  drag = {
    mode: 'move',
    id: el.id,
    startX: e.clientX,
    startY: e.clientY,
    startPx: el.x,
    startPy: el.y,
  }
  lastPatch = null
  listen()
  e.preventDefault()
}

function startScale(e: MouseEvent, el: OverlayElement, corner: string) {
  const c = centerOf(el)
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect) {
    return
  }
  // 鼠标相对元素中心的距离（用显示坐标）。等比缩放靠距离比，抓哪个角都一样
  const mx = e.clientX - rect.left
  const my = e.clientY - rect.top
  const dist = Math.hypot(mx - c.x, my - c.y)
  drag = {
    mode: 'scale',
    id: el.id,
    cx: c.x,
    cy: c.y,
    startDist: Math.max(1, dist),
    startW: el.width,
  }
  // 角手柄各自的光标（对角方向）
  void corner
  lastPatch = null
  listen()
  e.preventDefault()
}

function startRotate(e: MouseEvent, el: OverlayElement) {
  const c = centerOf(el)
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect) {
    return
  }
  const mx = e.clientX - rect.left
  const my = e.clientY - rect.top
  // 以"正上方为 0°、顺时针增长"记录起始角
  const startAngle = (Math.atan2(mx - c.x, -(my - c.y)) * 180) / Math.PI
  drag = {
    mode: 'rotate',
    id: el.id,
    cx: c.x,
    cy: c.y,
    startAngle,
    startRot: el.rotation,
  }
  lastPatch = null
  listen()
  e.preventDefault()
}

function onMove(e: MouseEvent) {
  const rect = rootRef.value?.getBoundingClientRect()
  if (!drag || !rect || rect.width <= 0 || rect.height <= 0) {
    return
  }
  const mx = e.clientX - rect.left
  const my = e.clientY - rect.top

  if (drag.mode === 'move') {
    const dx = (e.clientX - drag.startX) / rect.width
    const dy = (e.clientY - drag.startY) / rect.height
    const pos = clampOverlayPos(drag.startPx + dx, drag.startPy + dy)
    lastPatch = { x: pos.x, y: pos.y }
  } else if (drag.mode === 'scale') {
    const dist = Math.hypot(mx - drag.cx, my - drag.cy)
    // 距离比即缩放比：从中心向外拖变大使元素变大
    const ratio = dist / drag.startDist
    lastPatch = { width: clampOverlayWidth(drag.startW * ratio) }
  } else {
    const angle = (Math.atan2(mx - drag.cx, -(my - drag.cy)) * 180) / Math.PI
    let next = drag.startRot + (angle - drag.startAngle)
    // Shift 吸附到 15° 的倍数（对齐用）
    if (e.shiftKey) {
      next = Math.round(next / 15) * 15
    }
    lastPatch = { rotation: normalizeAngle(next) }
  }

  emit('live', drag.id, lastPatch)
}

function onUp() {
  if (drag && lastPatch) {
    // 只在真正变过时写历史（点一下没拖动不该产生一步）
    emit('commit', drag.id, lastPatch)
  }
  drag = null
  lastPatch = null
  unlisten()
}

function listen() {
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
}

function unlisten() {
  window.removeEventListener('mousemove', onMove)
  window.removeEventListener('mouseup', onUp)
}

/** 点空白处取消选中。 */
function onBackdropDown() {
  emit('select', null)
}

onUnmounted(unlisten)

const activeEl = computed(() => props.elements.find((e) => e.id === props.selectedId) ?? null)
defineExpose({ activeEl })
</script>

<style scoped>
.overlay-layer {
  /* 接收鼠标事件；z-index 低于裁剪层（裁剪时元素不可编辑） */
  z-index: 5;
}

/*
 * 元素选择框。
 * 用虚线 + 半透明白，在明暗画面上都能看清；`box-sizing: border-box`
 * 保证框与元素实际尺寸一致（否则手柄会偏出 1px）。
 */
.ov-box {
  position: absolute;
  box-sizing: border-box;
  cursor: move;
}

.ov-box-active {
  outline: 1.5px dashed rgba(255, 255, 255, 0.95);
  outline-offset: 0;
  /* 深色环境下白虚线可能看不清，加一层黑色投影描边兜底 */
  filter: drop-shadow(0 0 1px rgba(0, 0, 0, 0.9));
}

.ov-handle {
  position: absolute;
  width: 12px;
  height: 12px;
  background: #fff;
  border: 1.5px solid rgba(0, 0, 0, 0.4);
  border-radius: 2px;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: center;
  color: rgba(0, 0, 0, 0.6);
}

.ov-rotate {
  left: 50%;
  top: -24px;
  margin-left: -6px;
  border-radius: 50%;
  cursor: grab;
}
.ov-rotate:active {
  cursor: grabbing;
}

.ov-scale {
  cursor: nwse-resize;
}
.ov-c-nw {
  left: -6px;
  top: -6px;
}
.ov-c-ne {
  right: -6px;
  top: -6px;
  cursor: nesw-resize;
}
.ov-c-sw {
  left: -6px;
  bottom: -6px;
  cursor: nesw-resize;
}
.ov-c-se {
  right: -6px;
  bottom: -6px;
}
</style>
