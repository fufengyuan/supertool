<template>
  <div class="space-y-2.5">
    <!-- 工具选择 -->
    <div>
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">工具</div>
      <div class="grid grid-cols-2 gap-1">
        <button
          v-for="k in KINDS"
          :key="k.id"
          class="flex items-center gap-1 px-2 py-1.5 rounded-md text-[10px] transition-colors"
          :class="activeKind === k.id
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          :title="k.hint"
          @click="$emit('kind', k.id)"
        >
          <SvgIcon :name="k.icon" size="10" class="shrink-0" />
          <span class="truncate">{{ k.label }}</span>
        </button>
      </div>
      <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">{{ activeHint }}</p>
    </div>

    <!-- ============ 笔刷类参数（画笔/马赛克/模糊）============ -->
    <template v-if="activeKind !== 'region'">
      <!-- 颜色（仅画笔） -->
      <div v-if="activeKind === 'brush'" class="flex items-center gap-1.5">
        <span class="text-[10px] text-base-content/70 shrink-0">颜色</span>
        <input
          type="color"
          :value="params.color"
          class="w-8 h-6 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
          @input="patch({ color: ($event.target as HTMLInputElement).value })"
        />
        <div class="flex gap-1 flex-wrap">
          <button
            v-for="c in BRUSH_COLOR_PRESETS"
            :key="c"
            class="w-4 h-4 rounded border border-base-content/20"
            :style="{ background: c }"
            :title="c"
            @click="patch({ color: c })"
          ></button>
        </div>
      </div>

      <!-- 笔刷大小 -->
      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">笔刷大小</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ pct(params.size) }}</span>
        </div>
        <input
          type="range"
          :min="STROKE_MIN_SIZE"
          :max="STROKE_MAX_SIZE"
          step="0.002"
          :value="params.size"
          class="range range-primary range-xs w-full"
          @input="patchLive({ size: Number(($event.target as HTMLInputElement).value) })"
          @change="patch({ size: Number(($event.target as HTMLInputElement).value) })"
        />
      </div>

      <!-- 硬度 -->
      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">边缘硬度</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ pct(params.hardness) }}</span>
        </div>
        <input
          type="range"
          min="0"
          max="1"
          step="0.05"
          :value="params.hardness"
          class="range range-primary range-xs w-full"
          @input="patchLive({ hardness: Number(($event.target as HTMLInputElement).value) })"
          @change="patch({ hardness: Number(($event.target as HTMLInputElement).value) })"
        />
        <p class="text-[10px] text-base-content/40 mt-0.5 leading-relaxed">
          低硬度边缘更柔和，适合修图；高硬度边界清晰，适合做 UI 标注。
        </p>
      </div>

      <!-- 马赛克块大小 -->
      <div v-if="activeKind === 'mosaic'">
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">马赛克块大小</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ pct(params.mosaicSize) }}</span>
        </div>
        <input
          type="range"
          :min="MOSAIC_MIN_SIZE"
          :max="MOSAIC_MAX_SIZE"
          step="0.002"
          :value="params.mosaicSize"
          class="range range-primary range-xs w-full"
          @input="patchLive({ mosaicSize: Number(($event.target as HTMLInputElement).value) })"
          @change="patch({ mosaicSize: Number(($event.target as HTMLInputElement).value) })"
        />
        <p class="text-[10px] text-base-content/40 mt-0.5 leading-relaxed">
          块越大越看不清内容，但过大会失去画面信息。打码证件号建议 2%~4%。
        </p>
      </div>

      <!-- 模糊半径 -->
      <div v-if="activeKind === 'blur'">
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">模糊强度</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ pct(params.blurRadius) }}</span>
        </div>
        <input
          type="range"
          :min="BLUR_MIN_RADIUS"
          :max="BLUR_MAX_RADIUS"
          step="0.001"
          :value="params.blurRadius"
          class="range range-primary range-xs w-full"
          @input="patchLive({ blurRadius: Number(($event.target as HTMLInputElement).value) })"
          @change="patch({ blurRadius: Number(($event.target as HTMLInputElement).value) })"
        />
        <p class="text-[10px] text-base-content/40 mt-0.5 leading-relaxed">
          模糊比马赛克更自然，但强度不足时可能仍能辨认内容。
        </p>
      </div>

      <!-- 不透明度 -->
      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">不透明度</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ pct(params.opacity) }}</span>
        </div>
        <input
          type="range"
          min="0.05"
          max="1"
          step="0.05"
          :value="params.opacity"
          class="range range-primary range-xs w-full"
          @input="patchLive({ opacity: Number(($event.target as HTMLInputElement).value) })"
          @change="patch({ opacity: Number(($event.target as HTMLInputElement).value) })"
        />
      </div>
    </template>

    <!-- ============ 局部调整参数 ============ -->
    <template v-else>
      <p class="text-[10px] text-base-content/50 leading-relaxed">
        在右侧画面上拖出要调整的范围，下面的参数只作用于该区域。
      </p>

      <!-- 区域滤镜 -->
      <div>
        <div class="flex items-center justify-between mb-1.5">
          <span class="text-[10px] font-medium text-base-content/70">区域调整</span>
          <button
            class="btn btn-ghost btn-xs text-[10px]"
            :disabled="!regionDirty"
            @click="resetRegion"
          >重置</button>
        </div>
        <div class="grid grid-cols-4 gap-1 mb-1.5">
          <button
            v-for="p in QUICK_PRESETS"
            :key="p.id"
            class="py-1 rounded text-[10px] transition-colors truncate px-0.5"
            :class="presetActive(p.id)
              ? 'bg-primary text-primary-content shadow-sm'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            :title="p.hint"
            @click="applyQuickPreset(p.id)"
          >{{ p.label }}</button>
        </div>

        <div v-for="s in REGION_SLIDERS" :key="s.key" class="mb-1.5">
          <div class="flex items-center justify-between mb-0.5">
            <span class="text-[10px] text-base-content/70">{{ s.label }}</span>
            <span class="text-[10px] font-mono text-base-content/50">{{ fmtNum(s.key) }}</span>
          </div>
          <input
            type="range"
            :min="s.min"
            :max="s.max"
            :step="s.step"
            :value="regionValue(s.key)"
            class="range range-primary range-xs w-full"
            @input="patchRegionLive({ [s.key]: Number(($event.target as HTMLInputElement).value) })"
            @change="patchRegion({ [s.key]: Number(($event.target as HTMLInputElement).value) })"
          />
        </div>
      </div>

      <!-- HSL -->
      <div class="border-t border-base-300 pt-2">
        <label class="flex items-center gap-2 cursor-pointer mb-1.5">
          <input
            type="checkbox"
            :checked="regionHsl.enabled"
            class="checkbox checkbox-xs checkbox-primary"
            @change="patchRegionHsl({ enabled: ($event.target as HTMLInputElement).checked })"
          />
          <span class="text-[10px] font-medium">按色相精准调色</span>
        </label>

        <template v-if="regionHsl.enabled">
          <!-- 色相选择条 -->
          <div class="mb-1.5">
            <div class="flex items-center justify-between mb-1">
              <span class="text-[10px] text-base-content/70">目标色相</span>
              <span class="text-[10px] font-mono text-base-content/50">{{ Math.round(regionHsl.hue) }}°</span>
            </div>
            <input
              type="range"
              min="0"
              max="360"
              step="1"
              :value="regionHsl.hue"
              class="range range-xs w-full hue-range"
              @input="patchRegionHsl({ hue: Number(($event.target as HTMLInputElement).value) })"
            />
            <div class="hue-strip mt-1"></div>
          </div>

          <div v-for="s in HSL_SLIDERS" :key="s.key" class="mb-1.5">
            <div class="flex items-center justify-between mb-0.5">
              <span class="text-[10px] text-base-content/70">{{ s.label }}</span>
              <span class="text-[10px] font-mono text-base-content/50">{{ fmtHsl(s.key) }}</span>
            </div>
            <input
              type="range"
              :min="s.min"
              :max="s.max"
              :step="s.step"
              :value="regionHsl[s.key]"
              class="range range-primary range-xs w-full"
              @input="patchRegionHsl({ [s.key]: Number(($event.target as HTMLInputElement).value) })"
            />
          </div>
          <p class="text-[10px] text-base-content/40 leading-relaxed">
            只改选中色相附近的像素，其余原样。想"只让天空更蓝"就选蓝色区。
          </p>
        </template>
      </div>
    </template>

    <!-- ============ 笔迹列表 ============ -->
    <div v-if="strokes.length" class="border-t border-base-300 pt-2.5">
      <div class="flex items-center justify-between mb-1.5">
        <span class="text-[10px] font-medium text-base-content/70">笔迹（{{ strokes.length }}）</span>
        <button
          class="btn btn-ghost btn-xs text-[10px] text-base-content/50 hover:text-error"
          @click="$emit('clear-all')"
        >全部清除</button>
      </div>
      <div class="space-y-1 max-h-40 overflow-y-auto">
        <div
          v-for="(s, i) in [...strokes].reverse()"
          :key="s.id"
          class="flex items-center gap-1.5 bg-base-200 rounded px-2 py-1"
        >
          <span class="text-[10px] font-mono text-base-content/40 w-4 shrink-0">{{ strokes.length - i }}</span>
          <span
            v-if="s.kind === 'brush'"
            class="w-3 h-3 rounded-sm border border-base-content/20 shrink-0"
            :style="{ background: s.color }"
          ></span>
          <SvgIcon v-else :name="kindIcon(s.kind)" size="10" class="shrink-0 text-base-content/50" />
          <span class="text-[10px] text-base-content/70 truncate flex-1">{{ kindLabel(s.kind) }}</span>
          <button
            class="btn btn-ghost btn-xs px-1 text-base-content/40 hover:text-error"
            title="删除这条笔迹"
            @click="$emit('remove', s.id)"
          >
            <SvgIcon name="x" size="10" />
          </button>
        </div>
      </div>
    </div>
    <p v-else class="text-[10px] text-base-content/40 leading-relaxed">
      还没有笔迹。在右侧画面上按住拖动画出效果。
    </p>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'PaintPanel' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed } from 'vue'
import {
  type Stroke,
  type StrokeKind,
  type HslConfig,
  type FilterConfig,
  type Rect,
  BRUSH_COLOR_PRESETS,
  STROKE_MIN_SIZE,
  STROKE_MAX_SIZE,
  MOSAIC_MIN_SIZE,
  MOSAIC_MAX_SIZE,
  BLUR_MIN_RADIUS,
  BLUR_MAX_RADIUS,
  NEUTRAL_FILTER,
  DEFAULT_HSL,
} from '@/utils/imageOps'

const props = defineProps<{
  /** 当前工具类型（决定面板显示哪些参数）。 */
  activeKind: StrokeKind
  /** 当前参数（尚未落成笔迹时用来预览笔刷）。 */
  params: Omit<Stroke, 'id' | 'kind'>
  /** 已有笔迹（列表展示与"最后一条的参数"来源）。 */
  strokes: Stroke[]
  /** 区域框（区域模式用）。 */
  region: Rect
}>()

const emit = defineEmits<{
  (e: 'kind', kind: StrokeKind): void
  (e: 'remove', id: string): void
  (e: 'clear-all'): void
  /** 提交参数（写历史）。 */
  (e: 'patch', patch: Partial<Omit<Stroke, 'id' | 'kind'>>): void
  /** 实时预览（不写历史）。 */
  (e: 'live', patch: Partial<Omit<Stroke, 'id' | 'kind'>>): void
}>()

const KINDS: { id: StrokeKind; label: string; icon: string; hint: string }[] = [
  { id: 'brush', label: '画笔', icon: 'pencil', hint: '在画面上自由涂色（画线、圈注、涂鸦）' },
  { id: 'mosaic', label: '马赛克', icon: 'grid', hint: '把涂抹处打成马赛克，用于遮挡敏感信息' },
  { id: 'blur', label: '模糊', icon: 'droplet', hint: '涂抹处做模糊，比马赛克更自然的遮挡' },
  { id: 'region', label: '局部调整', icon: 'crop', hint: '框选一块区域，单独调色（不影响其他部分）' },
]

/**
 * 局部调整的快捷预设。
 *
 * 用「意图」命名而不是「参数名」：用户想的是"提亮一下"而不是"亮度 ×1.3"，
 * 预设把意图与参数绑定，降低心智负担。
 */
const QUICK_PRESETS: { id: string; label: string; hint: string; patch: Partial<FilterConfig> }[] = [
  { id: 'none', label: '原样', hint: '不调整', patch: {} },
  { id: 'bright', label: '提亮', hint: '亮度 ×1.35', patch: { brightness: 1.35 } },
  { id: 'dark', label: '压暗', hint: '亮度 ×0.7', patch: { brightness: 0.7 } },
  { id: 'vivid', label: '加饱和', hint: '饱和度 ×1.5', patch: { saturation: 1.5 } },
  { id: 'gray', label: '去色', hint: '饱和度 0（灰）', patch: { saturation: 0 } },
  { id: 'warm', label: '暖调', hint: '色温 +0.6', patch: { temperature: 0.6 } },
  { id: 'cool', label: '冷调', hint: '色温 -0.6', patch: { temperature: -0.6 } },
  { id: 'sharp', label: '锐化', hint: '锐化 0.7', patch: { sharpen: 0.7 } },
]

type RegionKey = keyof FilterConfig
const REGION_SLIDERS: { key: RegionKey; label: string; min: number; max: number; step: number }[] = [
  { key: 'brightness', label: '亮度', min: 0.4, max: 2, step: 0.01 },
  { key: 'contrast', label: '对比度', min: 0.4, max: 2, step: 0.01 },
  { key: 'saturation', label: '饱和度', min: 0, max: 2, step: 0.01 },
  { key: 'temperature', label: '色温', min: -1, max: 1, step: 0.01 },
  { key: 'sharpen', label: '锐化', min: 0, max: 1, step: 0.01 },
  { key: 'fade', label: '褪色', min: 0, max: 1, step: 0.01 },
]

type HslKey = 'range' | 'feather' | 'hueShift' | 'saturation' | 'lightness'
const HSL_SLIDERS: { key: HslKey; label: string; min: number; max: number; step: number }[] = [
  { key: 'range', label: '作用范围', min: 5, max: 180, step: 1 },
  { key: 'feather', label: '边缘羽化', min: 0, max: 1, step: 0.05 },
  { key: 'hueShift', label: '色相偏移', min: -180, max: 180, step: 1 },
  { key: 'saturation', label: '饱和度', min: 0, max: 2, step: 0.01 },
  { key: 'lightness', label: '明度', min: 0, max: 2, step: 0.01 },
]

const activeHint = computed(() => KINDS.find((k) => k.id === props.activeKind)?.hint ?? '')

/** 最后一条笔迹的参数（用作 UI 的"当前值"来源）。 */
const lastStroke = computed(() => props.strokes[props.strokes.length - 1] ?? null)

/**
 * 区域参数取值：优先取**最后一条 region 笔迹**，没有则用传入的 params。
 *
 * 为什么不是纯用 props.params：区域参数改动会立即 commit 成一条笔迹，
 * 之后 props.params 就不代表"画面上生效的值"了 —— 必须从笔迹反读，
 * 否则用户改完参数再进来会看到滑块跳回默认值。
 */
const regionConfig = computed<FilterConfig>(() => {
  const last = props.strokes.filter((s) => s.kind === 'region').slice(-1)[0]
  return last ? last.regionFilters : props.params.regionFilters
})

const regionHsl = computed<HslConfig>(() => {
  const last = props.strokes.filter((s) => s.kind === 'region').slice(-1)[0]
  return last ? last.regionHsl : props.params.regionHsl
})

/** 区域是否被改动过（决定"重置"按钮是否可用）。 */
const regionDirty = computed(() => {
  const f = regionConfig.value
  const h = regionHsl.value
  return (
    JSON.stringify(f) !== JSON.stringify(NEUTRAL_FILTER) ||
    JSON.stringify(h) !== JSON.stringify(DEFAULT_HSL)
  )
})

function regionValue(key: RegionKey): number {
  return regionConfig.value[key]
}

function fmtNum(key: RegionKey): string {
  const v = regionConfig.value[key]
  if (key === 'temperature') {
    return (v >= 0 ? '+' : '') + v.toFixed(2)
  }
  return Number(v).toFixed(2)
}

function fmtHsl(key: HslKey): string {
  const v = regionHsl.value[key]
  if (key === 'range') {
    return `${Math.round(v)}°`
  }
  if (key === 'hueShift') {
    return `${v > 0 ? '+' : ''}${Math.round(v)}°`
  }
  return Number(v).toFixed(2)
}

/** 某个快捷预设是否与当前参数匹配。 */
function presetActive(id: string): boolean {
  const p = QUICK_PRESETS.find((x) => x.id === id)
  if (!p) {
    return false
  }
  const target = { ...NEUTRAL_FILTER, ...p.patch }
  return JSON.stringify(target) === JSON.stringify(regionConfig.value)
}

function applyQuickPreset(id: string) {
  const p = QUICK_PRESETS.find((x) => x.id === id)
  if (!p) {
    return
  }
  patchRegion({ ...NEUTRAL_FILTER, ...p.patch })
}

function resetRegion() {
  emit('patch', { regionFilters: { ...NEUTRAL_FILTER }, regionHsl: { ...DEFAULT_HSL } })
}

/** 区域参数（滤镜）改动。 */
function patchRegion(patch: Partial<FilterConfig>) {
  emit('patch', { regionFilters: { ...regionConfig.value, ...patch } })
}

function patchRegionLive(patch: Partial<FilterConfig>) {
  emit('live', { regionFilters: { ...regionConfig.value, ...patch } })
}

/** 区域参数（HSL）改动。HSL 变化频繁（拖滑块），故每次都走 live + patch 双发。 */
function patchRegionHsl(patch: Partial<HslConfig>) {
  emit('patch', { regionHsl: { ...regionHsl.value, ...patch } })
}

function pct(v: number): string {
  return `${Math.round(v * 1000) / 10}%`
}

function kindLabel(k: StrokeKind): string {
  return KINDS.find((x) => x.id === k)?.label ?? k
}

function kindIcon(k: StrokeKind): string {
  return KINDS.find((x) => x.id === k)?.icon ?? 'dot'
}

function patch(p: Partial<Omit<Stroke, 'id' | 'kind'>>) {
  emit('patch', p)
}

function patchLive(p: Partial<Omit<Stroke, 'id' | 'kind'>>) {
  emit('live', p)
}

void lastStroke
</script>

<style scoped>
/*
 * 色相轨道：用 conic/linear 渐变铺出 0..360 的色环展开。
 * 浏览器原生 range 无法按渐变着色（只能整个滑块一个色），所以用一条
 * 独立的色带做"视觉标尺"，range 作为无色的取值控件叠在上面。
 */
.hue-strip {
  height: 8px;
  border-radius: 4px;
  background: linear-gradient(
    to right,
    #ff0000 0%,
    #ffff00 16.66%,
    #00ff00 33.33%,
    #00ffff 50%,
    #0000ff 66.66%,
    #ff00ff 83.33%,
    #ff0000 100%
  );
}

/* 色相滑块本体：轨道透明（色带已在下方单独画），只留手柄 */
.hue-range {
  --range-shdw: transparent;
  background: transparent;
  height: 8px;
}
</style>
