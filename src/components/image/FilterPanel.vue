<template>
  <div class="space-y-2.5">
    <!-- 预设 -->
    <div>
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">预设</div>
      <div class="grid grid-cols-4 gap-1">
        <button
          v-for="p in FILTER_PRESETS"
          :key="p.id"
          class="py-1.5 rounded-md text-[10px] transition-colors truncate px-1"
          :class="activePreset === p.id
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          @click="applyPreset(p)"
        >
          {{ p.label }}
        </button>
      </div>
    </div>

    <!-- 手动微调 -->
    <div class="border-t border-base-300 pt-2.5 space-y-2">
      <div class="flex items-center justify-between">
        <span class="text-[10px] font-medium text-base-content/70">微调</span>
        <button
          class="btn btn-ghost btn-xs text-[10px]"
          :disabled="isNeutral"
          @click="resetAll"
        >
          重置
        </button>
      </div>

      <div v-for="s in SLIDERS" :key="s.key">
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">{{ s.label }}</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ fmt(s.key, f[s.key]) }}</span>
        </div>
        <!--
          input 事件做实时预览、change 事件才写历史。
          滤镜是像素级运算，每次重绘都要搬运整张图；若逐次 commit，
          一次拖动会产生几十步历史且卡顿。
        -->
        <input
          type="range"
          :min="s.min"
          :max="s.max"
          :step="s.step"
          :value="f[s.key]"
          class="range range-primary range-xs w-full"
          @input="onLive(s.key, Number(($event.target as HTMLInputElement).value))"
          @change="onCommit(s.key, Number(($event.target as HTMLInputElement).value))"
        />
      </div>
    </div>

    <p class="text-[10px] text-base-content/40 leading-relaxed">
      滤镜在导出时按**原始分辨率**重算，所以放大预览不会损失画质。
    </p>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'FilterPanel' })

import { computed } from 'vue'
import {
  type FilterConfig,
  FILTER_PRESETS,
  type FilterPreset,
  NEUTRAL_FILTER,
  isNeutralFilter,
} from '@/utils/imageOps'

const props = defineProps<{ f: FilterConfig }>()

const emit = defineEmits<{
  (e: 'commit', mutate: (s: { filters: FilterConfig }) => void): void
  (e: 'live', mutate: (s: { filters: FilterConfig }) => void): void
}>()

type NumericKey = 'brightness' | 'contrast' | 'saturation' | 'temperature' | 'sharpen' | 'fade'

interface SliderDef {
  key: NumericKey
  label: string
  min: number
  max: number
  step: number
  /** 中性值，用于显示 `1.00` 而不是让人猜。 */
  neutral: number
}

const SLIDERS: SliderDef[] = [
  { key: 'brightness', label: '亮度', min: 0.5, max: 1.8, step: 0.01, neutral: 1 },
  { key: 'contrast', label: '对比度', min: 0.5, max: 1.8, step: 0.01, neutral: 1 },
  { key: 'saturation', label: '饱和度', min: 0, max: 2, step: 0.01, neutral: 1 },
  { key: 'temperature', label: '色温', min: -1, max: 1, step: 0.01, neutral: 0 },
  { key: 'sharpen', label: '锐化', min: 0, max: 1, step: 0.01, neutral: 0 },
  { key: 'fade', label: '复古', min: 0, max: 1, step: 0.01, neutral: 0 },
]

const isNeutral = computed(() => isNeutralFilter(props.f))

/** 当前匹配的预设 id（无匹配则为空，表示"自定义"）。 */
const activePreset = computed(() => {
  const hit = FILTER_PRESETS.find((p) =>
    SLIDERS.every((s) => Math.abs(p.config[s.key] - props.f[s.key]) < 0.001),
  )
  return hit?.id ?? ''
})

/**
 * 数值显示。
 *
 * 色温带正负号（它是有方向的量，`+0.50` 与 `0.50` 的心智不同），
 * 其余是倍率，只保留两位小数（`1.20` 一眼看出"多两成"）。
 */
function fmt(key: NumericKey, v: number): string {
  const n = Number(v)
  if (Number.isNaN(n)) { return '—' }
  if (key === 'temperature') {
    return (n >= 0 ? '+' : '') + n.toFixed(2)
  }
  return n.toFixed(2)
}

function applyPreset(p: FilterPreset) {
  emit('commit', (s) => {
    s.filters = { ...p.config }
  })
}

function resetAll() {
  emit('commit', (s) => {
    s.filters = { ...NEUTRAL_FILTER }
  })
}

function onLive(key: NumericKey, value: number) {
  emit('live', (s) => {
    s.filters = { ...s.filters, [key]: value }
  })
}

function onCommit(key: NumericKey, value: number) {
  emit('commit', (s) => {
    s.filters = { ...s.filters, [key]: value }
  })
}
</script>