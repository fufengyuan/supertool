<template>
  <div ref="wrapRef" class="relative flex-1 flex items-center justify-center overflow-hidden p-4">
    <!-- 无图：占位 -->
    <div
      v-if="!hasImage"
      class="flex flex-col items-center justify-center text-base-content/30 gap-2"
    >
      <SvgIcon name="image" size="32" class="opacity-20" />
      <span class="text-xs">选择图片开始编辑</span>
    </div>

    <!--
      棋盘格底纹：透明背景时用来区分"这里是透明的"与"这里是白色的"。
      纯 CSS 画（不用图片），随主题不变 —— 它表达的是"透明"这个语义，
      不是主题色，所以固定用中性灰。
    -->
    <div
      v-show="hasImage"
      class="editor-stage relative rounded shadow-sm overflow-hidden"
      :style="stageStyle"
    >
      <div class="checkerboard absolute inset-0"></div>
      <canvas ref="canvasRef" class="relative block max-w-full max-h-full" :style="canvasStyle"></canvas>

      <!-- 裁剪叠加层：只在裁剪工具下出现，覆盖在画布上 -->
      <slot name="overlay" :display-w="stageW" :display-h="stageH" />
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'ImageEditorCanvas' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'

const props = defineProps<{
  /** 编辑器实例（由父级持有，这里只负责把画布接上去并触发重绘）。 */
  canvas: HTMLCanvasElement | null
  hasImage: boolean
  /** 预览尺寸（已按上限缩放）。 */
  previewW: number
  previewH: number
  /** 输出逻辑尺寸（用于显示比例提示）。 */
  outputW: number
  outputH: number
}>()

const emit = defineEmits<{
  /** 画布元素就绪（父级据此把 ref 交给编辑器）。 */
  (e: 'ready', el: HTMLCanvasElement | null): void
}>()

/** 画布的**实际显示尺寸**（供叠加层把比例坐标换算成像素）。 */
const stageW = computed(() => parseFloat(canvasStyle.value.width) || 0)
const stageH = computed(() => parseFloat(canvasStyle.value.height) || 0)

const wrapRef = ref<HTMLDivElement>()
const canvasRef = ref<HTMLCanvasElement>()

// 把真实画布元素交给父级（父级持有编辑器实例，需要它来绘制）
onMounted(() => emit('ready', canvasRef.value ?? null))
onUnmounted(() => emit('ready', null))

/**
 * 画布的显示尺寸。
 *
 * 限制最大宽高，避免大图把容器撑破；`object-fit` 在这里不适用
 * （canvas 是按属性宽高绘制的），所以直接用 CSS 尺寸缩放显示。
 */
const canvasStyle = computed(() => {
  const maxW = Math.max(0, (wrapRef.value?.clientWidth ?? 800) - 32)
  const maxH = Math.max(0, (wrapRef.value?.clientHeight ?? 600) - 32)
  let dw = props.previewW
  let dh = props.previewH
  if (dw > 0 && dh > 0 && maxW > 0 && maxH > 0) {
    const scale = Math.min(1, maxW / dw, maxH / dh)
    dw = Math.round(dw * scale)
    dh = Math.round(dh * scale)
  }
  return {
    width: `${Math.max(1, dw)}px`,
    height: `${Math.max(1, dh)}px`,
  }
})

const stageStyle = computed(() => {
  const s = canvasStyle.value
  return { width: s.width, height: s.height }
})

// 容器尺寸变化时重新计算显示尺寸（否则窗口缩小后画布溢出）
let ro: ResizeObserver | null = null
const viewport = ref(0)

onMounted(() => {
  if (!wrapRef.value) { return }
  ro = new ResizeObserver(() => {
    // 用一个计数值触发 computed 重算（computed 读的是 DOM 尺寸，非响应式）
    viewport.value++
  })
  ro.observe(wrapRef.value)
})

onUnmounted(() => {
  ro?.disconnect()
})

// viewport 变化时让 canvasStyle 重新求值
watch(viewport, () => { /* 触发 canvasStyle 重算 */ })
</script>

<style scoped>
/*
 * 棋盘格：用两个 45° 渐变叠加出 16px 的方格。
 * 固定灰色（不随主题）—— 它表达"透明"语义，换主题时不该变色。
 */
.checkerboard {
  background-image:
    linear-gradient(45deg, #d8d8d8 25%, transparent 25%),
    linear-gradient(-45deg, #d8d8d8 25%, transparent 25%),
    linear-gradient(45deg, transparent 75%, #d8d8d8 75%),
    linear-gradient(-45deg, transparent 75%, #d8d8d8 75%);
  background-size: 16px 16px;
  background-position: 0 0, 0 8px, 8px -8px, -8px 0;
  background-color: #f0f0f0;
}

.editor-stage {
  /* 让画布与棋盘格尺寸一致 */
  line-height: 0;
}
</style>