<template>
  <!--
    智能消除 / 扩图面板。

    # 交互设计：为什么"涂抹"而不是"框选"

    消除的难点从来不是"填什么"，而是**指定要消除哪里**。框选对不规则物体
    （电线、路人、水印文字）很不友好 —— 框大了会连带消掉不想动的部分。
    涂抹可以精确圈出目标，且**复用已有的画笔交互**（用户已熟悉），
    蒙版直接由笔迹栅格化得到，无需新交互模式。
  -->
  <div class="space-y-2.5">
    <!-- 未就绪引导 -->
    <div v-if="status && !status.runtime" class="bg-warning/10 border border-warning/30 rounded-lg p-2.5">
      <p class="text-[10px] text-warning font-medium mb-1">AI 推理环境未安装</p>
      <p class="text-[10px] text-base-content/60 leading-relaxed">
        需要 Python 环境（onnxruntime + pillow）。可先在「智能抠图」里点「一键安装」。
      </p>
    </div>

    <!-- 模型未下载 -->
    <div
      v-else-if="status && !modelReady"
      class="bg-info/10 border border-info/25 rounded-lg p-2.5"
    >
      <p class="text-[10px] text-base-content/70 leading-relaxed mb-2">
        需要先下载修复模型 {{ modelInfo?.label || '' }}（约 {{ modelInfo?.downloadMb }}MB）。
      </p>
      <button class="btn btn-info btn-xs w-full" :disabled="downloading" @click="$emit('ensure-model')">
        <span v-if="downloading" class="loading loading-spinner loading-xs"></span>
        {{ downloading ? '正在下载…' : '下载模型' }}
      </button>
    </div>

    <template v-else>
      <!-- 模式切换：消除 / 扩图 -->
      <div>
        <label class="block text-[10px] font-medium text-base-content/60 mb-1">处理方式</label>
        <div class="grid grid-cols-2 gap-1.5">
          <button
            v-for="m in MODES"
            :key="m.id"
            class="btn btn-xs"
            :class="mode === m.id ? 'btn-primary' : 'btn-ghost bg-base-200'"
            :title="m.hint"
            @click="$emit('mode', m.id)"
          >
            {{ m.label }}
          </button>
        </div>
        <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">{{ currentModeHint }}</p>
      </div>

      <!-- 消除模式：笔刷参数 -->
      <template v-if="mode === 'erase'">
        <div>
          <label class="block text-[10px] font-medium text-base-content/60 mb-1">
            笔刷大小
            <span class="text-base-content/40">{{ Math.round(brushSize * 100) }}%</span>
          </label>
          <input
            :value="brushSize"
            type="range"
            min="0.01"
            max="0.3"
            step="0.005"
            class="range range-xs range-primary"
            @input="$emit('brush-size', Number(($event.target as HTMLInputElement).value))"
          />
          <div class="flex gap-1 mt-1">
            <button
              v-for="s in BRUSH_PRESETS"
              :key="s.label"
              class="btn btn-ghost btn-xs flex-1 text-[10px] bg-base-200"
              :class="{ 'btn-active': Math.abs(brushSize - s.value) < 0.001 }"
              @click="$emit('brush-size', s.value)"
            >
              {{ s.label }}
            </button>
          </div>
        </div>
      </template>

      <!-- 扩图模式：扩边比例 -->
      <template v-else>
        <div>
          <label class="block text-[10px] font-medium text-base-content/60 mb-1">
            扩展比例
            <span class="text-base-content/40">{{ Math.round(expand * 100) }}%</span>
          </label>
          <input
            :value="expand"
            type="range"
            min="0.05"
            max="0.6"
            step="0.05"
            class="range range-xs range-primary"
            @input="$emit('expand', Number(($event.target as HTMLInputElement).value))"
          />
          <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
            四周各扩展 {{ Math.round(expand * 100) }}%，AI 会依据画面内容自然延伸
          </p>
        </div>
      </template>

      <!-- 操作按钮 -->
      <button
        class="btn btn-primary btn-xs w-full"
        :disabled="!canRun"
        :title="runHint"
        @click="$emit('run')"
      >
        <span v-if="running" class="loading loading-spinner loading-xs"></span>
        {{ running ? (progressMessage || '处理中…') : runLabel }}
      </button>
      <button v-if="running" class="btn btn-ghost btn-xs w-full text-[10px]" @click="$emit('cancel')">
        取消
      </button>

      <!-- 结果状态 -->
      <div v-if="doneMessage" class="bg-success/10 border border-success/25 rounded-lg p-2.5">
        <p class="text-[10px] text-base-content/70">{{ doneMessage }}</p>
      </div>

      <p class="text-[10px] text-base-content/40 leading-relaxed">
        {{ mode === 'erase' ? '在右侧预览上涂抹要消除的区域，然后点上方按钮' : '点上方按钮即可向外扩展画面' }}
      </p>
    </template>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'ErasePanel' })

import { computed } from 'vue'

export type EraseMode = 'erase' | 'expand'

const props = defineProps<{
  mode: EraseMode
  /** 笔刷半径（画布宽的比例）。 */
  brushSize: number
  /** 扩图比例。 */
  expand: number
  /** 是否正在处理。 */
  running: boolean
  /** 处理中的阶段文案。 */
  progressMessage: string
  /** 完成提示。 */
  doneMessage: string
  /** AI 环境状态。 */
  status: {
    modelsDir: string
    runtime: boolean
    models: Record<string, { label: string; ready: boolean; sizeMb: number; downloadMb: number }>
  } | null
  /** 是否正在下载模型。 */
  downloading: boolean
}>()

const emit = defineEmits<{
  (e: 'mode', mode: EraseMode): void
  (e: 'brush-size', size: number): void
  (e: 'expand', ratio: number): void
  (e: 'run'): void
  (e: 'cancel'): void
  (e: 'ensure-model'): void
}>()

const MODES: { id: EraseMode; label: string; hint: string }[] = [
  { id: 'erase', label: '消除', hint: '涂抹要去掉的物体，AI 用周围内容填补' },
  { id: 'expand', label: '扩图', hint: '向四周扩展画布，AI 补全新区域' },
]

/** 笔刷大小预设。用"细/中/粗"而非数值 —— 用户关心的是"够不够涂到"。 */
const BRUSH_PRESETS = [
  { label: '细', value: 0.02 },
  { label: '中', value: 0.05 },
  { label: '粗', value: 0.12 },
]

const modelInfo = computed(() => props.status?.models?.lama)
const modelReady = computed(() => !!modelInfo.value?.ready)

const currentModeHint = computed(() =>
  props.mode === 'erase'
    ? '涂抹要去掉的物体，AI 会用周围内容把它填补掉'
    : '向外扩展画布，AI 依据画面内容补全新区域',
)

const runLabel = computed(() => (props.mode === 'erase' ? '开始消除' : '开始扩图'))

/** 消除模式必须先涂（没蒙版不知道消哪）；扩图模式不需要。 */
const canRun = computed(() => {
  if (props.running || !modelReady.value) {
    return false
  }
  return true
})

const runHint = computed(() => {
  if (!modelReady.value) {
    return '请先下载模型'
  }
  return ''
})

void emit
</script>
