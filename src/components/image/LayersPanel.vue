<template>
  <div class="space-y-2.5">
    <!-- 图层列表 -->
    <div>
      <div class="flex items-center justify-between mb-1.5">
        <span class="text-[10px] font-medium text-base-content/70">图层（{{ elements.length }}）</span>
        <button
          v-if="elements.length"
          class="btn btn-ghost btn-xs text-[10px] text-base-content/50 hover:text-error"
          @click="$emit('clear-all')"
        >全部清除</button>
      </div>

      <p v-if="!elements.length" class="text-[10px] text-base-content/40 leading-relaxed">
        还没有图层。用上方按钮添加文字或贴纸，它会出现在画布上，可拖动、缩放、旋转。
      </p>

      <!--
        列表**倒序**显示：画布上后添加的在最上层，列表最上方对应最上层
        —— 与 PS/美图秀秀的图层面板一致。列表里的层级按钮因此要反过来语义。
      -->
      <div v-else class="space-y-1">
        <div
          v-for="el in reversed"
          :key="el.id"
          class="flex items-center gap-1.5 rounded px-2 py-1 cursor-pointer transition-colors"
          :class="el.id === selectedId
            ? 'bg-primary/15 ring-1 ring-primary/40'
            : 'bg-base-200 hover:bg-base-300'"
          @click="$emit('select', el.id)"
        >
          <span class="text-[13px] leading-none shrink-0">{{ el.kind === 'sticker' ? el.emoji : 'T' }}</span>
          <span class="text-[10px] truncate flex-1" :class="el.id === selectedId ? 'text-base-content' : 'text-base-content/70'">
            {{ el.kind === 'sticker' ? '贴纸' : (el.text.trim() || '空文字') }}
          </span>
          <!-- 层级：列表里「上移」= z-order 往后（盖住更多） -->
          <button
            class="btn btn-ghost btn-xs px-1 text-[10px]"
            :disabled="isTop(el)"
            title="上移一层"
            @click.stop="$emit('move', el.id, 1)"
          >↑</button>
          <button
            class="btn btn-ghost btn-xs px-1 text-[10px]"
            :disabled="isBottom(el)"
            title="下移一层"
            @click.stop="$emit('move', el.id, -1)"
          >↓</button>
          <button
            class="btn btn-ghost btn-xs px-1 text-base-content/40 hover:text-error"
            title="删除"
            @click.stop="$emit('remove', el.id)"
          >
            <SvgIcon name="x" size="10" />
          </button>
        </div>
      </div>
    </div>

    <!-- 添加按钮 -->
    <div class="flex items-center gap-1.5 border-t border-base-300 pt-2.5">
      <button class="btn btn-ghost btn-xs flex-1 gap-1 text-[10px]" @click="$emit('add-text')">
        <SvgIcon name="fileText" size="10" />
        加文字
      </button>
      <button class="btn btn-ghost btn-xs flex-1 gap-1 text-[10px]" @click="$emit('add-sticker')">
        <SvgIcon name="smile" size="10" />
        加贴纸
      </button>
    </div>

    <!-- ============ 选中元素的属性 ============ -->
    <div v-if="active" class="border-t border-base-300 pt-2.5 space-y-2.5">
      <!-- 贴纸选择 -->
      <div v-if="active.kind === 'sticker'">
        <div class="flex items-center gap-1 mb-1.5">
          <button
            v-for="g in STICKER_GROUPS"
            :key="g.id"
            class="px-1.5 py-0.5 rounded text-[10px] transition-colors"
            :class="stickerGroup === g.id
              ? 'bg-primary text-primary-content'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            @click="stickerGroup = g.id"
          >{{ g.label }}</button>
        </div>
        <div class="grid grid-cols-8 gap-0.5">
          <button
            v-for="s in currentStickers"
            :key="s"
            class="aspect-square rounded hover:bg-base-300 text-[16px] leading-none flex items-center justify-center transition-colors"
            :class="active.emoji === s ? 'bg-primary/20 ring-1 ring-primary/40' : ''"
            @click="patch({ emoji: s })"
          >{{ s }}</button>
        </div>
      </div>

      <!-- 文字内容与样式 -->
      <template v-else>
        <div>
          <label class="block text-[10px] font-medium text-base-content/70 mb-1">文字内容</label>
          <textarea
            :value="active.text"
            rows="2"
            maxlength="200"
            class="textarea textarea-bordered textarea-xs w-full text-[11px] leading-relaxed resize-none"
            placeholder="输入文字，按回车换行"
            @input="patchLive({ text: ($event.target as HTMLTextAreaElement).value })"
            @change="patch({ text: ($event.target as HTMLTextAreaElement).value })"
          ></textarea>
        </div>

        <!-- 字号 / 对齐 / 字形 -->
        <div>
          <div class="flex items-center justify-between mb-1">
            <span class="text-[10px] text-base-content/70">字号</span>
            <span class="text-[10px] font-mono text-base-content/50">{{ Math.round(active.fontSize * 1000) / 10 }}%</span>
          </div>
          <input
            type="range"
            :min="0.02"
            :max="0.3"
            step="0.005"
            :value="active.fontSize"
            class="range range-primary range-xs w-full"
            @input="patchLive({ fontSize: Number(($event.target as HTMLInputElement).value) })"
            @change="patch({ fontSize: Number(($event.target as HTMLInputElement).value) })"
          />
        </div>

        <div class="flex items-center gap-1">
          <button
            v-for="a in ALIGNS"
            :key="a.id"
            class="flex-1 py-1 rounded text-[10px] transition-colors"
            :class="active.align === a.id
              ? 'bg-primary text-primary-content'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            :title="a.label"
            @click="patch({ align: a.id })"
          >{{ a.short }}</button>
          <span class="w-1"></span>
          <button
            class="w-8 py-1 rounded text-[11px] font-bold transition-colors"
            :class="active.bold ? 'bg-primary text-primary-content' : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            title="加粗"
            @click="patch({ bold: !active.bold })"
          >B</button>
          <button
            class="w-8 py-1 rounded text-[11px] italic transition-colors"
            :class="active.italic ? 'bg-primary text-primary-content' : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            title="斜体"
            @click="patch({ italic: !active.italic })"
          >I</button>
        </div>

        <!-- 颜色 -->
        <div class="flex items-center gap-1.5">
          <input
            type="color"
            :value="active.color"
            class="w-8 h-6 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
            title="文字颜色"
            @input="patch({ color: ($event.target as HTMLInputElement).value })"
          />
          <div class="flex gap-1 flex-wrap">
            <button
              v-for="c in TEXT_COLOR_PRESETS"
              :key="c"
              class="w-4 h-4 rounded border border-base-content/20"
              :style="{ background: c }"
              :title="c"
              @click="patch({ color: c })"
            ></button>
          </div>
        </div>

        <!-- 描边 -->
        <div class="flex items-center gap-2">
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input
              type="checkbox"
              :checked="active.stroke"
              class="checkbox checkbox-xs checkbox-primary"
              @change="patch({ stroke: ($event.target as HTMLInputElement).checked })"
            />
            <span class="text-[10px] text-base-content/70">描边</span>
          </label>
          <input
            v-if="active.stroke"
            type="color"
            :value="active.strokeColor"
            class="w-8 h-6 rounded border border-base-content/20 cursor-pointer bg-transparent shrink-0"
            title="描边颜色"
            @input="patch({ strokeColor: ($event.target as HTMLInputElement).value })"
          />
          <span v-if="active.stroke" class="text-[10px] text-base-content/40">白字压在亮背景上时开启</span>
        </div>
      </template>

      <!-- 通用：不透明度 / 旋转 / 位置 -->
      <div class="space-y-2 border-t border-base-300 pt-2">
        <div v-for="s in COMMON_SLIDERS" :key="s.key">
          <div class="flex items-center justify-between mb-1">
            <span class="text-[10px] text-base-content/70">{{ s.label }}</span>
            <span class="text-[10px] font-mono text-base-content/50">{{ fmt(s.key) }}</span>
          </div>
          <input
            type="range"
            :min="s.min"
            :max="s.max"
            :step="s.step"
            :value="active[s.key]"
            class="range range-primary range-xs w-full"
            @input="patchLive({ [s.key]: Number(($event.target as HTMLInputElement).value) })"
            @change="patch({ [s.key]: Number(($event.target as HTMLInputElement).value) })"
          />
        </div>

        <div class="flex items-center gap-1">
          <span class="text-[10px] text-base-content/50 shrink-0">快捷</span>
          <button
            v-for="a in [0, 45, 90, 180]"
            :key="a"
            class="btn btn-ghost btn-xs text-[10px] px-1.5"
            @click="patch({ rotation: a })"
          >{{ a }}°</button>
          <button
            class="btn btn-ghost btn-xs text-[10px] px-1.5"
            title="比删除更轻——把元素挪回画面中心"
            @click="patch({ x: 0.5, y: 0.5 })"
          >居中</button>
        </div>

        <p class="text-[10px] text-base-content/40 leading-relaxed">
          也可以直接在画布上拖动元素位置，拖四角改大小，拖顶部圆点旋转（按住 Shift 按 15° 吸附）。
        </p>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'LayersPanel' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed, ref } from 'vue'
import {
  type OverlayElement,
  type OverlayAlign,
  type OverlayKind,
  STICKER_GROUPS,
  TEXT_COLOR_PRESETS,
} from '@/utils/imageOps'

const props = defineProps<{
  elements: OverlayElement[]
  selectedId: string | null
}>()

const emit = defineEmits<{
  (e: 'select', id: string | null): void
  (e: 'add-text'): void
  (e: 'add-sticker'): void
  (e: 'remove', id: string): void
  (e: 'move', id: string, dir: -1 | 1): void
  (e: 'clear-all'): void
  /** 提交（写历史）。 */
  (e: 'patch', id: string, patch: Partial<OverlayElement>): void
  /** 实时预览（不写历史）。 */
  (e: 'live', id: string, patch: Partial<OverlayElement>): void
}>()

const ALIGNS: { id: OverlayAlign; label: string; short: string }[] = [
  { id: 'left', label: '左对齐', short: '⇤' },
  { id: 'center', label: '居中', short: '⇔' },
  { id: 'right', label: '右对齐', short: '⇥' },
]

const stickerGroup = ref(STICKER_GROUPS[0].id)
const currentStickers = computed(
  () => STICKER_GROUPS.find((g) => g.id === stickerGroup.value)?.items ?? [],
)

/** 列表倒序：最上层显示在最前（见模板注释）。 */
const reversed = computed(() => [...props.elements].reverse())

const active = computed(
  () => props.elements.find((e) => e.id === props.selectedId) ?? null,
)

/** 是否已在最上层（z-order 数组末尾）。 */
function isTop(el: OverlayElement): boolean {
  return props.elements[props.elements.length - 1]?.id === el.id
}
function isBottom(el: OverlayElement): boolean {
  return props.elements[0]?.id === el.id
}

type CommonKey = 'rotation' | 'opacity'
const COMMON_SLIDERS: { key: CommonKey; label: string; min: number; max: number; step: number }[] = [
  { key: 'opacity', label: '不透明度', min: 0.05, max: 1, step: 0.05 },
  { key: 'rotation', label: '旋转', min: 0, max: 360, step: 1 },
]

function fmt(key: CommonKey): string {
  const v = active.value?.[key] ?? 0
  return key === 'opacity' ? `${Math.round(v * 100)}%` : `${Math.round(v)}°`
}

function patch(p: Partial<OverlayElement>) {
  if (active.value) {
    emit('patch', active.value.id, p)
  }
}

function patchLive(p: Partial<OverlayElement>) {
  if (active.value) {
    emit('live', active.value.id, p)
  }
}

/** 加贴纸时用当前分组的第一个，符合"点了就出现"的预期。 */
function pickSticker(): string {
  return currentStickers.value[0] ?? '😀'
}

defineExpose({ pickSticker })
/** 供父级读取当前分组的首选贴纸（避免父级也要维护分组状态）。 */
export type { OverlayKind }
</script>
