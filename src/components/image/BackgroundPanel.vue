<template>
  <div class="space-y-2.5">
    <!-- 背景类型 -->
    <div>
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">背景类型</div>
      <div class="grid grid-cols-4 gap-1">
        <button
          v-for="k in KINDS"
          :key="k.id"
          class="flex flex-col items-center gap-1 py-1.5 rounded-md text-[10px] transition-colors"
          :class="bg.kind === k.id
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          :title="k.hint"
          @click="setKind(k.id)"
        >
          <SvgIcon :name="k.icon" :size="12" />
          <span>{{ k.label }}</span>
        </button>
      </div>
    </div>

    <!-- 纯色 -->
    <div v-if="bg.kind === 'color'" class="space-y-2">
      <div class="flex items-center gap-2">
        <input
          type="color"
          :value="bg.color"
          class="w-8 h-7 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
          @input="onColorInput(($event.target as HTMLInputElement).value)"
        />
        <input
          :value="bg.color"
          class="input input-bordered input-xs flex-1 text-[11px] font-mono"
          placeholder="#ffffff"
          @change="onColorInput(($event.target as HTMLInputElement).value)"
        />
      </div>
      <div class="flex flex-wrap gap-1">
        <button
          v-for="c in PRESET_COLORS"
          :key="c"
          class="w-5 h-5 rounded border border-base-content/15 hover:scale-110 transition-transform"
          :style="{ background: c }"
          :title="c"
          @click="onColorInput(c)"
        ></button>
      </div>
    </div>

    <!-- 渐变 -->
    <div v-if="bg.kind === 'gradient'" class="space-y-2">
      <div
        class="h-8 rounded border border-base-content/15"
        :style="{ background: gradientPreview }"
      ></div>
      <div class="flex items-center gap-2">
        <input
          type="color"
          :value="bg.gradientFrom"
          class="w-8 h-7 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
          @input="onGradientInput('from', ($event.target as HTMLInputElement).value)"
        />
        <span class="text-[10px] text-base-content/40">→</span>
        <input
          type="color"
          :value="bg.gradientTo"
          class="w-8 h-7 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
          @input="onGradientInput('to', ($event.target as HTMLInputElement).value)"
        />
        <button
          class="btn btn-ghost btn-xs text-[10px] ml-auto"
          title="交换两端的颜色"
          @click="swapGradient"
        >
          <SvgIcon name="refresh" size="10" />
        </button>
      </div>
      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] font-medium text-base-content/70">方向</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ bg.gradientAngle }}°</span>
        </div>
        <!-- 角度用 input 实时预览、change 提交历史，避免拖动灌满撤销栈 -->
        <input
          type="range"
          min="0"
          max="360"
          :value="bg.gradientAngle"
          class="range range-primary range-xs w-full"
          @input="onAngleInput(Number(($event.target as HTMLInputElement).value))"
          @change="onAngleCommit(Number(($event.target as HTMLInputElement).value))"
        />
      </div>
      <div class="flex flex-wrap gap-1">
        <button
          v-for="g in PRESET_GRADIENTS"
          :key="g.label"
          class="h-5 px-2 rounded border border-base-content/15 text-[9px] hover:scale-105 transition-transform text-white/90"
          :style="{ background: `linear-gradient(90deg, ${g.from}, ${g.to})` }"
          :title="g.label"
          @click="applyPresetGradient(g)"
        ></button>
      </div>
    </div>

    <!-- 图片 -->
    <div v-if="bg.kind === 'image'" class="space-y-2">
      <button class="btn btn-ghost btn-xs w-full text-[10px]" @click="pickImage">
        {{ bg.imageAssetId ? '更换背景图…' : '选择背景图…' }}
      </button>
      <p v-if="bgImageName" class="text-[10px] text-base-content/40 truncate" :title="bgImageName">
        {{ bgImageName }}
      </p>
      <div v-if="bg.imageAssetId">
        <label class="text-[10px] font-medium text-base-content/70 block mb-1">填充方式</label>
        <select
          :value="bg.imageFit"
          class="select select-bordered select-xs w-full text-[10px] bg-picker-select"
          @change="onFitChange(($event.target as HTMLSelectElement).value as BgFit)"
        >
          <option value="cover">铺满（裁掉多余部分）</option>
          <option value="contain">完整显示（可能留边）</option>
          <option value="stretch">拉伸铺满（不保持比例）</option>
        </select>
      </div>
      <p v-else class="text-[10px] text-base-content/40 leading-relaxed">
        选择一张图片作为背景。配合抠图使用，可实现「换背景」。
      </p>
    </div>

    <!-- 透明 -->
    <p v-if="bg.kind === 'transparent'" class="text-[10px] text-base-content/40 leading-relaxed">
      导出 PNG 时背景为透明。适合后续自行合成到其他素材上。
    </p>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'BackgroundPanel' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed } from 'vue'
import type { BackgroundConfig, BackgroundKind, BgFit } from '@/utils/imageOps'

const props = defineProps<{
  bg: BackgroundConfig
  /** 背景图文件名（仅用于展示）。 */
  bgImageName?: string
}>()

const emit = defineEmits<{
  /** 提交一次变更（写入撤销历史）。 */
  (e: 'commit', mutate: (s: { background: BackgroundConfig }) => void): void
  /** 实时预览变更（不写入历史）。 */
  (e: 'live', mutate: (s: { background: BackgroundConfig }) => void): void
  /** 请求选择背景图。 */
  (e: 'pick-image'): void
}>()

const KINDS: { id: BackgroundKind; label: string; icon: string; hint: string }[] = [
  { id: 'transparent', label: '透明', icon: 'layers', hint: '导出 PNG 时保持透明' },
  { id: 'color', label: '纯色', icon: 'droplet', hint: '填充单一颜色' },
  { id: 'gradient', label: '渐变', icon: 'sliders', hint: '两种颜色之间过渡' },
  { id: 'image', label: '图片', icon: 'image', hint: '用一张图片作为背景' },
]

/** 常用颜色：白/黑/证件照常用的蓝红 + 几个中性色。 */
const PRESET_COLORS = [
  '#ffffff',
  '#000000',
  '#438edb', // 证件照标准蓝
  '#d9001b', // 证件照标准红
  '#f2f2f2',
  '#333333',
]

const PRESET_GRADIENTS = [
  { label: '浅蓝', from: '#ffffff', to: '#c7d2fe' },
  { label: '暖阳', from: '#fef3c7', to: '#fb923c' },
  { label: '薄荷', from: '#d1fae5', to: '#34d399' },
  { label: '暮色', from: '#312e81', to: '#c026d3' },
  { label: '灰调', from: '#f8fafc', to: '#94a3b8' },
]

const gradientPreview = computed(
  () => `linear-gradient(${props.bg.gradientAngle}deg, ${props.bg.gradientFrom}, ${props.bg.gradientTo})`,
)

function setKind(kind: BackgroundKind) {
  emit('commit', (s) => {
    s.background.kind = kind
  })
}

function onColorInput(color: string) {
  // 颜色选择器会连续触发 input，用 commit 会让撤销栈爆炸；
  // 但颜色是离散选择（不是连续拖动），每次变化都是有意为之，故用 commit。
  emit('commit', (s) => {
    s.background.color = color
  })
}

function onGradientInput(which: 'from' | 'to', color: string) {
  emit('commit', (s) => {
    if (which === 'from') {
      s.background.gradientFrom = color
    } else {
      s.background.gradientTo = color
    }
  })
}

function swapGradient() {
  emit('commit', (s) => {
    const { gradientFrom, gradientTo } = s.background
    s.background.gradientFrom = gradientTo
    s.background.gradientTo = gradientFrom
  })
}

/** 拖动中：实时预览，不写历史（否则一次拖动产生几十步）。 */
function onAngleInput(angle: number) {
  emit('live', (s) => {
    s.background.gradientAngle = angle
  })
}

/** 松手：把最终值写进历史。 */
function onAngleCommit(angle: number) {
  emit('commit', (s) => {
    s.background.gradientAngle = angle
  })
}

function applyPresetGradient(g: { from: string; to: string }) {
  emit('commit', (s) => {
    s.background.gradientFrom = g.from
    s.background.gradientTo = g.to
  })
}

function onFitChange(fit: BgFit) {
  emit('commit', (s) => {
    s.background.imageFit = fit
  })
}

function pickImage() {
  emit('pick-image')
}
</script>

<style scoped>
.bg-picker-select {
  font-size: 10px;
  color: var(--color-base-content, #1f2937);
}
.bg-picker-select option {
  color: var(--color-base-content, #1f2937);
  background: var(--color-base-100, #ffffff);
}
</style>