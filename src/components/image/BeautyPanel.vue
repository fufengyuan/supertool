<template>
  <div class="space-y-2.5">
    <!-- 工具选择 -->
    <div>
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">工具</div>
      <div class="grid grid-cols-2 gap-1">
        <button
          class="flex items-center gap-1 px-2 py-1.5 rounded-md text-[10px] transition-colors"
          :class="tab === 'smooth'
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          title="保留边缘的磨皮，只磨平坦区（皮肤），保留五官轮廓"
          @click="setTab('smooth')"
        >
          <SvgIcon name="droplet" size="10" class="shrink-0" />
          <span>磨皮</span>
        </button>
        <button
          class="flex items-center gap-1 px-2 py-1.5 rounded-md text-[10px] transition-colors"
          :class="tab === 'liquify'
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          title="手动推拉变形，用于瘦脸、收下巴、放大眼睛"
          @click="setTab('liquify')"
        >
          <SvgIcon name="tool" size="10" class="shrink-0" />
          <span>液化</span>
        </button>
      </div>
    </div>

    <!-- ============ 磨皮 ============ -->
    <template v-if="tab === 'smooth'">
      <label class="flex items-center gap-2 cursor-pointer">
        <input
          type="checkbox"
          :checked="smooth.enabled"
          class="checkbox checkbox-xs checkbox-primary"
          @change="$emit('smooth', { enabled: ($event.target as HTMLInputElement).checked })"
        />
        <span class="text-[10px] font-medium">启用磨皮</span>
      </label>

      <template v-if="smooth.enabled">
        <div v-for="s in SMOOTH_SLIDERS" :key="s.key">
          <div class="flex items-center justify-between mb-1">
            <span class="text-[10px] text-base-content/70">{{ s.label }}</span>
            <span class="text-[10px] font-mono text-base-content/50">{{ fmt(s.key) }}</span>
          </div>
          <input
            type="range"
            :min="s.min"
            :max="s.max"
            :step="s.step"
            :value="smooth[s.key]"
            class="range range-primary range-xs w-full"
            @input="$emit('smooth-live', { [s.key]: Number(($event.target as HTMLInputElement).value) })"
            @change="$emit('smooth', { [s.key]: Number(($event.target as HTMLInputElement).value) })"
          />
          <p v-if="s.hint" class="text-[10px] text-base-content/40 mt-0.5 leading-relaxed">
            {{ s.hint }}
          </p>
        </div>

        <!-- 快捷档位 -->
        <div>
          <div class="text-[10px] font-medium text-base-content/70 mb-1.5">快捷档位</div>
          <div class="grid grid-cols-3 gap-1">
            <button
              v-for="p in SMOOTH_PRESETS"
              :key="p.id"
              class="py-1.5 rounded-md text-[10px] transition-colors"
              :class="presetActive(p.id)
                ? 'bg-primary text-primary-content shadow-sm'
                : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
              :title="p.hint"
              @click="$emit('smooth', p.patch)"
            >{{ p.label }}</button>
          </div>
        </div>
      </template>

      <p v-else class="text-[10px] text-base-content/40 leading-relaxed">
        保边磨皮：只平滑平坦区域（皮肤），保留眼睛、头发、轮廓的锐利。
        不依赖人脸识别，风景与物体照片同样适用。
      </p>
    </template>

    <!-- ============ 液化 ============ -->
    <template v-else>
      <div>
        <div class="text-[10px] font-medium text-base-content/70 mb-1.5">操作</div>
        <div class="grid grid-cols-3 gap-1">
          <button
            v-for="k in LIQUIFY_KINDS"
            :key="k.id"
            class="py-1.5 rounded-md text-[10px] transition-colors"
            :class="kind === k.id
              ? 'bg-primary text-primary-content shadow-sm'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            :title="k.hint"
            @click="$emit('kind', k.id)"
          >{{ k.label }}</button>
        </div>
        <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">{{ kindHint }}</p>
      </div>

      <!-- 半径预设 -->
      <div>
        <div class="text-[10px] font-medium text-base-content/70 mb-1.5">笔刷大小</div>
        <div class="grid grid-cols-3 gap-1">
          <button
            v-for="p in LIQUIFY_PRESETS"
            :key="p.id"
            class="py-1.5 rounded-md text-[10px] transition-colors"
            :class="Math.abs(params.radius - p.radius) < 0.001
              ? 'bg-primary text-primary-content shadow-sm'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            :title="p.hint"
            @click="$emit('params', { radius: p.radius })"
          >{{ p.label }}</button>
        </div>
        <div class="flex items-center justify-between mt-1.5 mb-1">
          <span class="text-[10px] text-base-content/70">半径</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ pct(params.radius) }}</span>
        </div>
        <input
          type="range"
          :min="LIQUIFY_MIN_RADIUS"
          :max="LIQUIFY_MAX_RADIUS"
          step="0.01"
          :value="params.radius"
          class="range range-primary range-xs w-full"
          @input="$emit('params-live', { radius: Number(($event.target as HTMLInputElement).value) })"
          @change="$emit('params', { radius: Number(($event.target as HTMLInputElement).value) })"
        />
      </div>

      <!-- 强度（仅膨胀/收缩） -->
      <div v-if="kind !== 'push'">
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] text-base-content/70">强度</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ pct(params.strength) }}</span>
        </div>
        <input
          type="range"
          min="0.05"
          max="1"
          step="0.05"
          :value="params.strength"
          class="range range-primary range-xs w-full"
          @input="$emit('params-live', { strength: Number(($event.target as HTMLInputElement).value) })"
          @change="$emit('params', { strength: Number(($event.target as HTMLInputElement).value) })"
        />
      </div>

      <p class="text-[10px] text-base-content/50 leading-relaxed">
        在右侧画面上按住拖动：推拉会沿拖动方向挤压画面，膨胀/收缩以落点为中心缩放。
        瘦脸选「脸颊」档，从脸外侧向内侧推；放大眼睛选「眼睛」档，在眼睛上点一下用膨胀。
      </p>

      <!-- 操作列表 -->
      <div v-if="ops.length" class="border-t border-base-300 pt-2.5">
        <div class="flex items-center justify-between mb-1.5">
          <span class="text-[10px] font-medium text-base-content/70">操作（{{ ops.length }}）</span>
          <button
            class="btn btn-ghost btn-xs text-[10px] text-base-content/50 hover:text-error"
            @click="$emit('clear-ops')"
          >全部清除</button>
        </div>
        <div class="space-y-1 max-h-32 overflow-y-auto">
          <div
            v-for="(o, i) in [...ops].reverse()"
            :key="o.id"
            class="flex items-center gap-1.5 bg-base-200 rounded px-2 py-1"
          >
            <span class="text-[10px] font-mono text-base-content/40 w-4 shrink-0">{{ ops.length - i }}</span>
            <SvgIcon :name="kindIcon(o.kind)" size="10" class="shrink-0 text-base-content/50" />
            <span class="text-[10px] text-base-content/70 truncate flex-1">{{ kindLabel(o.kind) }}</span>
            <button
              class="btn btn-ghost btn-xs px-1 text-base-content/40 hover:text-error"
              title="删除这次操作"
              @click="$emit('remove-op', o.id)"
            >
              <SvgIcon name="x" size="10" />
            </button>
          </div>
        </div>
      </div>
      <p v-else class="text-[10px] text-base-content/40 leading-relaxed">
        还没有液化操作。在右侧画面上按住拖动即可变形。
      </p>
    </template>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'BeautyPanel' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed } from 'vue'
import {
  type SmoothConfig,
  type LiquifyOp,
  type LiquifyKind,
  DEFAULT_SMOOTH,
  LIQUIFY_PRESETS,
  LIQUIFY_MIN_RADIUS,
  LIQUIFY_MAX_RADIUS,
} from '@/utils/imageOps'

const props = defineProps<{
  smooth: SmoothConfig
  /** 当前液化参数（尚未落成操作时用来预览笔刷）。 */
  params: Omit<LiquifyOp, 'id'>
  /** 当前液化工具类型。 */
  kind: LiquifyKind
  /** 已有液化操作。 */
  ops: LiquifyOp[]
  /**
   * 当前页签（磨皮 / 液化）。
   *
   * ⚠️ 必须由父级持有，**不能用组件内的 ref**：切到其他工具时本组件会被
   * 卸载（`v-else-if` 分支），内部 ref 随之丢失 —— 用户切回来会发现
   * 自己选的页签被重置了。与涂抹面板的 `activeKind` 同理。
   */
  tab: 'smooth' | 'liquify'
}>()

const emit = defineEmits<{
  (e: 'smooth', patch: Partial<SmoothConfig>): void
  (e: 'smooth-live', patch: Partial<SmoothConfig>): void
  (e: 'kind', kind: LiquifyKind): void
  (e: 'params', patch: Partial<Omit<LiquifyOp, 'id'>>): void
  (e: 'params-live', patch: Partial<Omit<LiquifyOp, 'id'>>): void
  (e: 'remove-op', id: string): void
  (e: 'clear-ops'): void
  (e: 'tab', tab: 'smooth' | 'liquify'): void
}>()

/** 页签切换（状态在父级，这里只发事件）。 */
function setTab(t: 'smooth' | 'liquify') {
  emit('tab', t)
}

type SmoothKey = 'strength' | 'radius' | 'preserveEdges' | 'texture'

const SMOOTH_SLIDERS: {
  key: SmoothKey
  label: string
  min: number
  max: number
  step: number
  hint?: string
}[] = [
  { key: 'strength', label: '磨皮强度', min: 0, max: 1, step: 0.05 },
  { key: 'radius', label: '平滑范围', min: 0.001, max: 0.05, step: 0.001, hint: '越大越柔，也越慢' },
  {
    key: 'preserveEdges',
    label: '保边程度',
    min: 0,
    max: 1,
    step: 0.05,
    hint: '越高越只磨平坦区。过低会把五官轮廓一起磨掉',
  },
  {
    key: 'texture',
    label: '质感保留',
    min: 0,
    max: 1,
    step: 0.05,
    hint: '回加原图细节。调到 0 会得到过度平滑的"塑料脸"',
  },
]

/** 磨皮快捷档位（按"力度"命名，比裸数值直观）。 */
const SMOOTH_PRESETS: { id: string; label: string; hint: string; patch: Partial<SmoothConfig> }[] = [
  { id: 'light', label: '轻度', hint: '保留较多质感，适合已修过的图', patch: { strength: 0.35, radius: 0.005, preserveEdges: 0.85, texture: 0.5 } },
  { id: 'medium', label: '标准', hint: '日常人像的推荐值', patch: { ...DEFAULT_SMOOTH, enabled: true } },
  { id: 'strong', label: '强力', hint: '瑕疵较多时使用，质感会明显减弱', patch: { strength: 0.85, radius: 0.012, preserveEdges: 0.6, texture: 0.15 } },
]

const LIQUIFY_KINDS: { id: LiquifyKind; label: string; hint: string }[] = [
  { id: 'push', label: '推拉', hint: '沿拖动方向挤压画面。瘦脸、收下巴用这个' },
  { id: 'expand', label: '膨胀', hint: '以落点为中心向外放大。放大眼睛用这个' },
  { id: 'contract', label: '收缩', hint: '以落点为中心向内缩小。收窄鼻翼、下巴用这个' },
]

const kindHint = computed(() => LIQUIFY_KINDS.find((k) => k.id === props.kind)?.hint ?? '')

function kindLabel(k: LiquifyKind): string {
  return LIQUIFY_KINDS.find((x) => x.id === k)?.label ?? k
}

function kindIcon(k: LiquifyKind): string {
  if (k === 'expand') { return 'plus' }
  if (k === 'contract') { return 'minus' }
  return 'tool'
}

/** 当前磨皮参数是否匹配某个档位。 */
function presetActive(id: string): boolean {
  const p = SMOOTH_PRESETS.find((x) => x.id === id)
  if (!p) {
    return false
  }
  const target = { ...DEFAULT_SMOOTH, ...p.patch }
  return (
    Math.abs(target.strength - props.smooth.strength) < 0.001 &&
    Math.abs(target.radius - props.smooth.radius) < 0.0005 &&
    Math.abs(target.preserveEdges - props.smooth.preserveEdges) < 0.001 &&
    Math.abs(target.texture - props.smooth.texture) < 0.001
  )
}

function pct(v: number): string {
  return `${Math.round(v * 1000) / 10}%`
}

function fmt(key: SmoothKey): string {
  return pct(props.smooth[key])
}
</script>
