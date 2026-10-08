<template>
  <div class="space-y-2.5">
    <!-- 添加图片 -->
    <button class="btn btn-ghost btn-xs w-full text-[10px] gap-1" @click="$emit('add')">
      <SvgIcon name="upload" size="10" />
      添加图片
    </button>

    <!-- 图片列表 -->
    <div v-if="items.length" class="space-y-1">
      <div class="flex items-center justify-between">
        <span class="text-[10px] font-medium text-base-content/70">已选 {{ items.length }} 张</span>
        <button class="btn btn-ghost btn-xs text-[10px]" @click="$emit('clear')">清空</button>
      </div>
      <div
        v-for="(it, idx) in items"
        :key="it.id"
        class="flex items-center gap-1.5 bg-base-200 rounded px-2 py-1"
      >
        <span class="text-[10px] font-mono text-base-content/40 w-4 shrink-0">{{ idx + 1 }}</span>
        <span class="text-[10px] text-base-content/70 truncate flex-1" :title="it.name">{{ it.name }}</span>
        <button
          class="btn btn-ghost btn-xs px-1"
          :disabled="idx === 0"
          title="上移"
          @click="$emit('move', it.id, -1)"
        >↑</button>
        <button
          class="btn btn-ghost btn-xs px-1"
          :disabled="idx === items.length - 1"
          title="下移"
          @click="$emit('move', it.id, 1)"
        >↓</button>
        <button
          class="btn btn-ghost btn-xs px-1 text-base-content/40 hover:text-error"
          title="移除"
          @click="$emit('remove', it.id)"
        >
          <SvgIcon name="x" size="10" />
        </button>
      </div>
      <p v-if="items.length > 1" class="text-[10px] text-base-content/40 leading-relaxed">
        第一张图的宽高比决定整体画布高度，可用 ↑↓ 调整顺序。
      </p>
    </div>
    <p v-else class="text-[10px] text-base-content/40 leading-relaxed">还没有添加图片。</p>

    <!-- 版式 -->
    <div v-if="items.length" class="border-t border-base-300 pt-2.5">
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">版式</div>
      <div class="grid grid-cols-2 gap-1">
        <button
          v-for="l in COLLAGE_LAYOUTS"
          :key="l.id"
          class="py-1.5 px-1 rounded-md text-[10px] transition-colors truncate"
          :class="cfg.layout === l.id
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          :title="l.hint"
          @click="$emit('layout', l.id)"
        >
          {{ l.label }}
        </button>
      </div>
      <!-- 数量不匹配的提示：避免用户对着残缺网格困惑 -->
      <p v-if="countHint" class="text-[10px] text-warning/90 mt-1.5 leading-relaxed">{{ countHint }}</p>
    </div>

    <!-- 排版参数 -->
    <div v-if="items.length" class="border-t border-base-300 pt-2.5 space-y-2">
      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">间隔</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ cfg.gap }}</span>
        </div>
        <input
          type="range" min="0" max="60" step="1" :value="cfg.gap"
          class="range range-primary range-xs w-full"
          @input="$emit('live', { gap: Number(($event.target as HTMLInputElement).value) })"
          @change="$emit('config', { gap: Number(($event.target as HTMLInputElement).value) })"
        />
      </div>
      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">留白</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ cfg.padding }}</span>
        </div>
        <input
          type="range" min="0" max="80" step="1" :value="cfg.padding"
          class="range range-primary range-xs w-full"
          @input="$emit('live', { padding: Number(($event.target as HTMLInputElement).value) })"
          @change="$emit('config', { padding: Number(($event.target as HTMLInputElement).value) })"
        />
      </div>
      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">圆角</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ cfg.radius }}</span>
        </div>
        <input
          type="range" min="0" max="80" step="1" :value="cfg.radius"
          class="range range-primary range-xs w-full"
          @input="$emit('live', { radius: Number(($event.target as HTMLInputElement).value) })"
          @change="$emit('config', { radius: Number(($event.target as HTMLInputElement).value) })"
        />
      </div>
      <div class="flex items-center gap-2">
        <span class="text-[10px] text-base-content/70 shrink-0">底色</span>
        <input
          type="color"
          :value="cfg.background"
          class="w-8 h-6 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
          @input="$emit('config', { background: ($event.target as HTMLInputElement).value })"
        />
        <div class="flex gap-1 ml-auto">
          <button
            v-for="c in BG_PRESETS"
            :key="c"
            class="w-4 h-4 rounded border border-base-content/15"
            :style="{ background: c }"
            :title="c"
            @click="$emit('config', { background: c })"
          ></button>
        </div>
      </div>
      <p class="text-[10px] text-base-content/40 leading-relaxed">
        导出 {{ canvasW }}×{{ canvasH }} 像素。
      </p>
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'CollagePanel' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import { COLLAGE_LAYOUTS, type CollageItem } from '@/composables/useCollage'
import type { CollageConfig, CollageLayout } from '@/utils/imageOps'

const props = defineProps<{
  items: CollageItem[]
  cfg: CollageConfig
  countHint: string
  canvasW: number
  canvasH: number
}>()

defineEmits<{
  (e: 'add'): void
  (e: 'remove', id: string): void
  (e: 'move', id: string, dir: -1 | 1): void
  (e: 'clear'): void
  (e: 'layout', layout: CollageLayout): void
  /** 提交（写历史）。 */
  (e: 'config', patch: Partial<CollageConfig>): void
  /** 实时预览（不写历史）。 */
  (e: 'live', patch: Partial<CollageConfig>): void
}>()

const BG_PRESETS = ['#ffffff', '#000000', '#f2f2f2', '#1f2937']
</script>