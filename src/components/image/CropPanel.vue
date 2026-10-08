<template>
  <div class="space-y-2.5">
    <label class="flex items-center gap-2 cursor-pointer">
      <input
        type="checkbox"
        :checked="crop.enabled"
        class="checkbox checkbox-xs checkbox-primary"
        @change="$emit('config', { enabled: ($event.target as HTMLInputElement).checked })"
      />
      <span class="text-[10px] font-medium">启用裁剪</span>
    </label>

    <template v-if="crop.enabled">
      <p class="text-[10px] text-base-content/50 leading-relaxed">
        在右侧画面上拖动调整裁剪范围，拖四角/四边的手柄改大小。
      </p>

      <!-- 比例 -->
      <div>
        <div class="text-[10px] font-medium text-base-content/70 mb-1.5">比例</div>
        <div class="grid grid-cols-4 gap-1">
          <button
            v-for="a in CROP_ASPECTS"
            :key="a.label"
            class="py-1.5 rounded-md text-[10px] transition-colors"
            :class="crop.aspect === a.value
              ? 'bg-primary text-primary-content shadow-sm'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            @click="$emit('config', { aspect: a.value })"
          >
            {{ a.label }}
          </button>
        </div>
      </div>

      <!-- 精确输入（比例坐标 → 像素） -->
      <div>
        <div class="text-[10px] font-medium text-base-content/70 mb-1.5">精确数值</div>
        <div class="grid grid-cols-2 gap-1.5">
          <label v-for="f in FIELDS" :key="f.key" class="flex items-center gap-1">
            <span class="text-[10px] text-base-content/50 w-8 shrink-0">{{ f.label }}</span>
            <input
              type="number"
              :value="pixelValue(f.key)"
              :min="0"
              class="input input-bordered input-xs w-full text-[10px]"
              @change="onFieldInput(f.key, ($event.target as HTMLInputElement).value)"
            />
          </label>
        </div>
        <p class="text-[10px] text-base-content/40 mt-1">
          单位为像素，相对当前 {{ canvasW }} × {{ canvasH }} 的画面。
        </p>
      </div>

      <!-- 快捷操作 -->
      <div class="flex items-center gap-1.5">
        <button class="btn btn-ghost btn-xs flex-1 text-[10px]" @click="resetFull">全幅</button>
        <button class="btn btn-ghost btn-xs flex-1 text-[10px]" @click="centerSquare">居中方形</button>
        <button class="btn btn-ghost btn-xs flex-1 text-[10px]" @click="halve">裁一半</button>
      </div>

      <div class="bg-base-200 rounded px-2 py-1.5 text-[10px] text-base-content/60">
        裁剪后输出 <span class="font-mono text-base-content/80">{{ outW }} × {{ outH }}</span> 像素
      </div>
    </template>

    <p v-else class="text-[10px] text-base-content/40 leading-relaxed">
      裁剪只影响导出结果，原图不会被修改。启用后会叠加在抠图/滤镜等效果之上。
    </p>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'CropPanel' })

import { computed } from 'vue'
import {
  type CropConfig,
  type CropRect,
  CROP_ASPECTS,
  clampCropRect,
  cropRectToPixels,
} from '@/utils/imageOps'

const props = defineProps<{
  crop: CropConfig
  /** 变换后的完整画面尺寸（裁剪基于它）。 */
  canvasW: number
  canvasH: number
}>()

const emit = defineEmits<{
  (e: 'config', patch: Partial<CropConfig>): void
}>()

type FieldKey = 'x' | 'y' | 'w' | 'h'

const FIELDS: { key: FieldKey; label: string }[] = [
  { key: 'x', label: 'X' },
  { key: 'y', label: 'Y' },
  { key: 'w', label: '宽' },
  { key: 'h', label: '高' },
]

/** 比例坐标 → 像素数值。 */
function pixelValue(key: FieldKey): number {
  const p = props.crop.rect
  if (key === 'x') { return Math.round(p.x * props.canvasW) }
  if (key === 'y') { return Math.round(p.y * props.canvasH) }
  if (key === 'w') { return Math.round(p.w * props.canvasW) }
  return Math.round(p.h * props.canvasH)
}

/** 像素输入 → 比例坐标。 */
/**
 * 像素输入 → 比例坐标。
 *
 * ⚠️ 宽/高的语义是"**保持左上角不动**地改变尺寸"，而不是独立设置一个数值。
 * 曾把四个字段当成互相独立的量：把宽度改成 100 时 x 不动、高度也不动，
 * 于是得到 100×200 这种"半张图"——用户看到的却是自己只改了一项。
 * 裁剪框的直觉是"从一角收放"，所以改宽高以左上角为锚点。
 */
function onFieldInput(key: FieldKey, raw: string) {
  const n = Number(raw)
  if (!Number.isFinite(n) || n < 0) {
    return
  }
  // 空画布无法换算，直接忽略（避免除零得到 Infinity）
  if (props.canvasW <= 0 || props.canvasH <= 0) {
    return
  }

  const next: CropRect = { ...props.crop.rect }
  if (key === 'x') {
    next.x = n / props.canvasW
  } else if (key === 'y') {
    next.y = n / props.canvasH
  } else if (key === 'w') {
    // 左上角不动，只改宽度
    next.w = n / props.canvasW
  } else {
    next.h = n / props.canvasH
  }
  // 手输容易越界，必须夹回来（否则会裁出画布外的黑边）
  emit('config', { rect: clampCropRect(next) })
}

function resetFull() {
  emit('config', { rect: { x: 0, y: 0, w: 1, h: 1 } })
}

/** 居中方形：边长取短边的 80%。 */
function centerSquare() {
  const ratio = props.canvasH > 0 ? props.canvasW / props.canvasH : 1
  // 比例坐标下要得到"像素正方形"，宽高比需为 1/ratio
  const size = 0.8
  const w = ratio >= 1 ? size / ratio : size
  const h = ratio >= 1 ? size : size * ratio
  emit('config', { rect: { x: (1 - w) / 2, y: (1 - h) / 2, w, h } })
}

/** 保留中间一半。 */
function halve() {
  emit('config', { rect: { x: 0.25, y: 0.25, w: 0.5, h: 0.5 } })
}

/** 裁剪后的输出尺寸。 */
const outSize = computed(() => {
  const px = cropRectToPixels(props.crop.rect, props.canvasW, props.canvasH)
  return { w: px.w, h: px.h }
})
const outW = computed(() => outSize.value.w)
const outH = computed(() => outSize.value.h)
</script>