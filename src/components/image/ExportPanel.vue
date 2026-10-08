<template>
  <div class="space-y-2.5">
    <!-- 格式 -->
    <div>
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">格式</div>
      <div class="grid grid-cols-3 gap-1">
        <button
          v-for="f in FORMATS"
          :key="f.id"
          class="py-1.5 rounded-md text-[10px] transition-colors"
          :class="cfg.format === f.id
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          :title="f.hint"
          @click="$emit('config', { format: f.id })"
        >
          {{ f.label }}
        </button>
      </div>
      <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
        {{ currentFormatHint }}
      </p>
    </div>

    <!-- 质量（PNG 无损，不显示） -->
    <div v-if="supportsQuality">
      <div class="flex items-center justify-between mb-1">
        <span class="text-[10px] font-medium text-base-content/70">质量</span>
        <span class="text-[10px] font-mono text-base-content/50">{{ Math.round(cfg.quality * 100) }}%</span>
      </div>
      <input
        type="range" min="0.1" max="1" step="0.01" :value="cfg.quality"
        class="range range-primary range-xs w-full"
        @input="$emit('live', { quality: Number(($event.target as HTMLInputElement).value) })"
        @change="$emit('config', { quality: Number(($event.target as HTMLInputElement).value) })"
      />
      <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
        越低体积越小但画质损失越明显；80% 左右通常看不出差别。
      </p>
    </div>

    <!-- 输出尺寸 -->
    <div class="border-t border-base-300 pt-2.5">
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">输出尺寸</div>
      <div class="flex items-center gap-2">
        <input
          type="number"
          min="1"
          :value="cfg.width ?? ''"
          placeholder="原始"
          class="input input-bordered input-xs flex-1 text-[11px]"
          @change="onWidthInput(($event.target as HTMLInputElement).value)"
        />
        <span class="text-[10px] text-base-content/50 shrink-0">px 宽</span>
      </div>
      <!-- 快捷比例 -->
      <div class="flex flex-wrap gap-1 mt-1.5">
        <button
          v-for="p in PERCENTS"
          :key="p"
          class="btn btn-ghost btn-xs text-[10px] px-1.5"
          :class="{ 'text-primary': isPercentActive(p) }"
          @click="$emit('config', { width: Math.max(1, Math.round(baseW * p / 100)) })"
        >{{ p }}%</button>
        <button
          class="btn btn-ghost btn-xs text-[10px] px-1.5"
          :class="{ 'text-primary': cfg.width === null }"
          @click="$emit('config', { width: null })"
        >原始</button>
      </div>
      <div class="mt-1.5 text-[10px] text-base-content/50">
        将导出 <span class="font-mono text-base-content/70">{{ outW }} × {{ outH }}</span>
        <span v-if="cfg.width" class="text-base-content/40">（原 {{ baseW }} × {{ baseH }}）</span>
      </div>
    </div>

    <!-- PNG 提示透明 -->
    <p v-if="cfg.format === 'png'" class="text-[10px] text-base-content/40 leading-relaxed">
      PNG 保留透明通道，适合抠图后的素材。
    </p>
    <p v-else class="text-[10px] text-warning/80 leading-relaxed">
      JPEG 不支持透明，透明区域会变成白色。
    </p>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'ExportPanel' })

import {
  type ExportConfig,
  type ExportFormat,
  exportSize,
  formatSupportsQuality,
} from '@/utils/imageOps'
import { computed } from 'vue'

const props = defineProps<{
  cfg: ExportConfig
  /** 画布原始输出尺寸（未按导出宽缩放前）。 */
  baseW: number
  baseH: number
}>()

const emit = defineEmits<{
  (e: 'config', patch: Partial<ExportConfig>): void
  (e: 'live', patch: Partial<ExportConfig>): void
}>()

const FORMATS: { id: ExportFormat; label: string; hint: string; desc: string }[] = [
  { id: 'png', label: 'PNG', hint: '无损、支持透明', desc: '无损压缩、支持透明背景。体积通常最大。' },
  { id: 'jpeg', label: 'JPEG', hint: '有损、体积小', desc: '有损压缩、体积最小，适合照片分享。' },
  { id: 'webp', label: 'WebP', hint: '体积小、支持透明', desc: '同时支持有损与透明，体积通常比 JPEG 更小。' },
]

/** 快捷比例。 */
const PERCENTS = [25, 50, 75, 100]

const supportsQuality = computed(() => formatSupportsQuality(props.cfg.format))

const currentFormatHint = computed(
  () => FORMATS.find((f) => f.id === props.cfg.format)?.desc ?? '',
)

/** 导出尺寸（未缩放时等于画布尺寸）。 */
const outSize = computed(() => exportSize(props.baseW, props.baseH, props.cfg.width))
const outW = computed(() => outSize.value.w)
const outH = computed(() => outSize.value.h)

/**
 * 宽度输入。
 *
 * 空串 = 恢复原始尺寸（用户清空输入框的直觉就是"不要限制"），
 * 而不是解析成 0 导致导出空图。
 */
function onWidthInput(raw: string) {
  const v = raw.trim()
  if (!v) {
    emit('config', { width: null })
    return
  }
  const n = Number(v)
  if (!Number.isFinite(n) || n <= 0) {
    emit('config', { width: null })
    return
  }
  emit('config', { width: Math.round(n) })
}

/** 该百分比是否恰好命中当前宽度。 */
function isPercentActive(p: number): boolean {
  if (!props.cfg.width || props.baseW <= 0) {
    return false
  }
  return Math.abs(props.cfg.width - Math.round((props.baseW * p) / 100)) <= 1
}
</script>