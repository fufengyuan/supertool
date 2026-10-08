<template>
  <div class="space-y-2.5">
    <!-- 开关 -->
    <label class="flex items-center gap-2 cursor-pointer">
      <input
        type="checkbox"
        :checked="wm.enabled"
        class="checkbox checkbox-xs checkbox-primary"
        @change="onPatch({ enabled: ($event.target as HTMLInputElement).checked })"
      />
      <span class="text-[10px] font-medium">启用水印</span>
    </label>

    <template v-if="wm.enabled">
      <!-- 类型 -->
      <div>
        <div class="text-[10px] font-medium text-base-content/70 mb-1.5">类型</div>
        <div class="grid grid-cols-2 gap-1">
          <button
            v-for="k in KINDS"
            :key="k.id"
            class="py-1.5 rounded-md text-[10px] transition-colors"
            :class="wm.kind === k.id
              ? 'bg-primary text-primary-content shadow-sm'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            @click="onPatch({ kind: k.id })"
          >
            {{ k.label }}
          </button>
        </div>
      </div>

      <!-- 文字内容 -->
      <div v-if="wm.kind === 'text'">
        <label class="block text-[10px] font-medium text-base-content/70 mb-1">文字</label>
        <input
          :value="wm.text"
          maxlength="60"
          class="input input-bordered input-xs w-full text-[11px]"
          placeholder="输入水印文字"
          @input="onPatch({ text: ($event.target as HTMLInputElement).value })"
        />
        <div class="flex items-center gap-2 mt-1.5">
          <input
            type="color"
            :value="wm.color"
            class="w-8 h-6 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
            @input="onPatch({ color: ($event.target as HTMLInputElement).value })"
          />
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input
              type="checkbox"
              :checked="wm.stroke"
              class="checkbox checkbox-xs checkbox-primary"
              @change="onPatch({ stroke: ($event.target as HTMLInputElement).checked })"
            />
            <span class="text-[10px] text-base-content/70">描边</span>
          </label>
          <input
            v-if="wm.stroke"
            type="color"
            :value="wm.strokeColor"
            class="w-8 h-6 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
            title="描边颜色"
            @input="onPatch({ strokeColor: ($event.target as HTMLInputElement).value })"
          />
        </div>
        <p v-if="wm.stroke" class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
          浅色或多细节背景上的白字需要描边才看得清。
        </p>
      </div>

      <!-- 图片水印 -->
      <div v-else>
        <button class="btn btn-ghost btn-xs w-full text-[10px]" @click="$emit('pick-image')">
          {{ wm.imageAssetId ? '更换水印图…' : '选择水印图…' }}
        </button>
        <p v-if="imageName" class="text-[10px] text-base-content/40 truncate mt-1" :title="imageName">
          {{ imageName }}
        </p>
      </div>

      <!-- 位置 -->
      <div>
        <div class="text-[10px] font-medium text-base-content/70 mb-1.5">位置</div>
        <!-- 九宫格 + 平铺 -->
        <div class="grid grid-cols-3 gap-1">
          <button
            v-for="p in GRID_POSITIONS"
            :key="p.id"
            class="h-7 rounded border text-[9px] transition-colors"
            :class="wm.position === p.id
              ? 'bg-primary/20 border-primary text-primary'
              : 'border-base-300 hover:bg-base-200 text-base-content/50'"
            :title="p.label"
            @click="onPatch({ position: p.id })"
          >
            {{ p.short }}
          </button>
        </div>
        <button
          class="w-full mt-1 py-1.5 rounded-md text-[10px] transition-colors"
          :class="wm.position === 'tile'
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          title="平铺整个画面，最难被裁掉"
          @click="onPatch({ position: 'tile' })"
        >
          平铺整个画面
        </button>
        <p v-if="wm.position === 'tile'" class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
          相邻行会错开，任何裁剪都会切到部分水印，最难被整块去掉。
        </p>
      </div>

      <!-- 不透明度 / 大小 / 角度 -->
      <div class="space-y-2">
        <div v-for="s in SLIDERS" :key="s.key">
          <div class="flex items-center justify-between mb-1">
            <span class="text-[10px] text-base-content/70">{{ s.label }}</span>
            <span class="text-[10px] font-mono text-base-content/50">{{ fmt(s.key) }}</span>
          </div>
          <!-- 拖动实时预览、松手才写历史 -->
          <input
            type="range"
            :min="s.min"
            :max="s.max"
            :step="s.step"
            :value="wm[s.key]"
            class="range range-primary range-xs w-full"
            @input="onLive(s.key, Number(($event.target as HTMLInputElement).value))"
            @change="onPatch({ [s.key]: Number(($event.target as HTMLInputElement).value) })"
          />
        </div>
      </div>

      <!-- 常用角度 -->
      <div class="flex items-center gap-1">
        <span class="text-[10px] text-base-content/50 shrink-0">常用角度</span>
        <button
          v-for="a in [0, 30, 45, -30]"
          :key="a"
          class="btn btn-ghost btn-xs text-[10px] px-1.5"
          @click="onPatch({ rotation: a })"
        >{{ a }}°</button>
      </div>
    </template>

    <p v-else class="text-[10px] text-base-content/40 leading-relaxed">
      水印用于声明来源或版权。支持文字与图片、九个固定位置或全图平铺。
    </p>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'WatermarkPanel' })

import type { WatermarkConfig, WatermarkPosition } from '@/utils/imageOps'

const props = defineProps<{
  wm: WatermarkConfig
  /** 水印图文件名（展示用）。 */
  imageName?: string
}>()

const emit = defineEmits<{
  /** 提交变更（写历史）。 */
  (e: 'commit', mutate: (s: { watermark: WatermarkConfig }) => void): void
  /** 实时预览（不写历史）。 */
  (e: 'live', mutate: (s: { watermark: WatermarkConfig }) => void): void
  (e: 'pick-image'): void
}>()

const KINDS = [
  { id: 'text' as const, label: '文字水印' },
  { id: 'image' as const, label: '图片水印' },
]

/** 九宫格的顺序与视觉排布一致（左上→中上→右上→左中→…） */
const GRID_POSITIONS: { id: WatermarkPosition; label: string; short: string }[] = [
  { id: 'top-left', label: '左上', short: '↖' },
  { id: 'top-center', label: '中上', short: '↑' },
  { id: 'top-right', label: '右上', short: '↗' },
  { id: 'middle-left', label: '左中', short: '←' },
  { id: 'center', label: '正中', short: '⊙' },
  { id: 'middle-right', label: '右中', short: '→' },
  { id: 'bottom-left', label: '左下', short: '↙' },
  { id: 'bottom-center', label: '中下', short: '↓' },
  { id: 'bottom-right', label: '右下', short: '↘' },
]

type NumKey = 'opacity' | 'scale' | 'rotation'

const SLIDERS: { key: NumKey; label: string; min: number; max: number; step: number }[] = [
  { key: 'scale', label: '大小', min: 0.02, max: 0.2, step: 0.005 },
  { key: 'opacity', label: '不透明度', min: 0.05, max: 1, step: 0.05 },
  { key: 'rotation', label: '旋转', min: -90, max: 90, step: 1 },
]

/** 数值显示：比例显示成百分比更直观，角度带单位。 */
function fmt(key: NumKey): string {
  const v = props.wm[key]
  if (key === 'scale') { return `${Math.round(v * 100)}%` }
  if (key === 'opacity') { return `${Math.round(v * 100)}%` }
  return `${v}°`
}

function onPatch(patch: Partial<WatermarkConfig>) {
  emit('commit', (s) => {
    s.watermark = { ...s.watermark, ...patch }
  })
}

function onLive(key: NumKey, value: number) {
  emit('live', (s) => {
    s.watermark = { ...s.watermark, [key]: value }
  })
}
</script>