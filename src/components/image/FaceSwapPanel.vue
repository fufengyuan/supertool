<template>
  <!--
    AI 换脸面板。

    # 交互设计：为什么是"选一张源脸"而不是"在画布上框两张脸"

    换脸需要两张脸：**目标脸**（画布上现有的）和**源脸**（要变成谁）。
    目标脸就在编辑器里，选它最简单的方式是自动取"画面中最大的人脸"
    —— 无需用户操作，且符合直觉（想换的通常是主角）。
    源脸则必须是**另一张独立照片**（用户手里现成的证件照/自拍），
    它天然不在画布上，所以只能让用户自己选文件。
    若强行要求用户在画布上框两张脸，反而排除了"源脸不在画布上"这个主流场景。

    # 许可证
    inswapper / buffalo_l 为 InsightFace 预训练模型，**仅限非商业用途**。
    本项目为非商业开源项目，符合限制；这里显式告知用户，避免误用于商业场景。
  -->
  <div class="space-y-2.5">
    <!-- 未就绪引导 -->
    <div v-if="status && !status.runtime" class="bg-warning/10 border border-warning/30 rounded-lg p-2.5">
      <p class="text-[10px] text-warning font-medium mb-1">AI 推理环境未安装</p>
      <p class="text-[10px] text-base-content/60 leading-relaxed">
        需要 Python 环境（onnxruntime + pillow + scikit-image）。可先在「智能抠图」里点「一键安装」。
      </p>
    </div>

    <!-- 模型未下载：换脸要三个模型，一次下齐 -->
    <div
      v-else-if="status && !modelReady"
      class="bg-info/10 border border-info/25 rounded-lg p-2.5"
    >
      <p class="text-[10px] text-base-content/70 leading-relaxed mb-2">
        换脸需下载 3 个模型（人脸检测 + 特征提取 + 换脸网络），共约
        {{ totalDownloadMb }}MB。这是首次使用的一次性开销。
      </p>
      <button class="btn btn-info btn-xs w-full" :disabled="downloading" @click="$emit('ensure-face-model', model === 'inswapper' ? 'face' : model === 'hyperswap' ? 'face-hyperswap' : 'face-hyperswap_1a')">
        <span v-if="downloading" class="loading loading-spinner loading-xs"></span>
        {{ downloading ? '正在下载…' : '下载模型' }}
      </button>
    </div>

    <template v-else>
      <!-- 源脸选择 -->
      <div>
        <label class="block text-[10px] font-medium text-base-content/60 mb-1">源脸（换成人脸来自这张图）</label>
        <div class="flex items-center gap-2">
          <div
            class="w-12 h-12 rounded-lg border border-base-300 bg-base-200 overflow-hidden shrink-0 flex items-center justify-center"
          >
            <img v-if="sourcePreview" :src="sourcePreview" class="w-full h-full object-cover" alt="源脸" />
            <span v-else class="text-[9px] text-base-content/30">未选</span>
          </div>
          <button class="btn btn-xs btn-ghost bg-base-200 flex-1" @click="$emit('pick-source')">
            {{ sourcePreview ? '重新选择' : '选择照片' }}
          </button>
        </div>
        <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
          选一张<strong>正脸清晰、光线充足</strong>的照片效果最好；侧脸或遮挡会让换脸结果失真。
        </p>
      </div>

      <!-- 目标脸说明 -->
      <div class="bg-base-200/60 rounded-lg p-2">
        <p class="text-[10px] text-base-content/60 leading-relaxed">
          将自动替换<strong>画面中最大的人脸</strong>。想换其他脸，请先裁剪到只剩那张脸。
        </p>
      </div>

      <!-- 细节修复开关（实验性，默认关） -->
      <div>
        <label class="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            class="checkbox checkbox-xs"
            :checked="restore"
            @change="$emit('toggle-restore', ($event.target as HTMLInputElement).checked)"
          />
          <span class="text-[10px] text-base-content/70">细节修复（实验性）</span>
        </label>
        <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
          ⚠️ 实测会把皮肤修成"蜡像"（塑料感、发际线改写），默认关闭。
          开启需额外下载约 340MB 修复模型，耗时也会增加。
        </p>
        <button
          v-if="restore && !restoreReady"
          class="btn btn-info btn-xs w-full mt-1.5"
          :disabled="downloading"
          @click="$emit('ensure-restore-model')"
        >
          <span v-if="downloading" class="loading loading-spinner loading-xs"></span>
          {{ downloading ? '正在下载…' : '下载修复模型（340MB）' }}
        </button>
      </div>

      <!-- 模型选择（三选一，各需单独下载） -->
      <div>
        <label class="block text-[10px] font-medium text-base-content/60 mb-1">换脸模型</label>
        <select
          class="select select-bordered select-xs w-full text-[11px]"
          :value="model"
          @change="$emit('update:model', ($event.target as HTMLSelectElement).value as any)"
        >
          <option value="hyperswap_1a">HyperSwap 1a · 256px 保身份（推荐）</option>
          <option value="hyperswap">HyperSwap 1c · 256px 高画质</option>
          <option value="inswapper">InSwapper · 128px 经典</option>
        </select>
        <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
          {{ model === 'inswapper' ? '经典模型，实测相似度略低、最慢。' : '256 原生分辨率：相似度与速度均优于 128 老模型，换模型需另下 ' + (model === 'hyperswap' ? '260' : '384') + 'MB。' }}
        </p>
      </div>

      <!-- 非商业用途提示 -->
      <div class="bg-warning/10 border border-warning/25 rounded-lg p-2">
        <p class="text-[10px] text-base-content/60 leading-relaxed">
          ⚠️ 换脸模型仅供<strong>非商业研究与个人使用</strong>。请勿用于伪造他人身份、传播虚假信息等用途。
        </p>
      </div>

      <!-- 执行 -->
      <button
        class="btn btn-primary btn-xs w-full"
        :disabled="running || !sourceBase64"
        @click="$emit('run')"
      >
        <span v-if="running" class="loading loading-spinner loading-xs"></span>
        {{ running ? '处理中…' : '开始换脸' }}
      </button>

      <!-- 进行中：阶段文案 + 取消 -->
      <template v-if="running">
        <p class="text-[10px] text-base-content/50 text-center">{{ progressMessage || '准备中…' }}</p>
        <button class="btn btn-ghost btn-xs w-full" @click="$emit('cancel')">取消</button>
      </template>

      <!-- 完成 -->
      <p v-if="doneMessage && !running" class="text-[10px] text-success text-center">{{ doneMessage }}</p>
    </template>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'FaceSwapPanel' })

import { computed } from 'vue'

/** 换脸必需的模型。gfpgan（修复）是显式可选项，不在此列 ——
 * 它会把结果修成蜡像（两轮实测负优化），默认不启用也不默认下载。
 * swapper 由所选模型决定（inswapper → 'swapper'，hyperswap → 'swapper_hyperswap'）。 */
const FACE_MODEL_KEYS = ['det', 'rec'] as const

const props = defineProps<{
  /** 源脸预览（data URL 或对象 URL）。 */
  sourcePreview: string
  /** 源脸的 base64（未选时为空串）。 */
  sourceBase64: string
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
  /** 是否启用细节修复（实验性，默认关：GFPGAN 会蜡像化）。 */
  restore: boolean
  /** 修复模型是否已就绪。 */
  restoreReady: boolean
  /** 换脸模型选择。 */
  model: 'inswapper' | 'hyperswap' | 'hyperswap_1a'
}>()

defineEmits<{
  (e: 'pick-source'): void
  (e: 'run'): void
  (e: 'cancel'): void
  (e: 'ensure-model'): void
  (e: 'ensure-face-model', group: 'face' | 'face-hyperswap' | 'face-hyperswap_1a'): void
  (e: 'ensure-restore-model'): void
  (e: 'toggle-restore', on: boolean): void
  (e: 'update:model', m: 'inswapper' | 'hyperswap' | 'hyperswap_1a'): void
}>()

/** 所选模型对应的模型 key（status.models 里的名字）。 */
const MODEL_STATUS_KEY: Record<string, string> = {
  inswapper: 'swapper',
  hyperswap: 'swapper_hyperswap',
  hyperswap_1a: 'swapper_hyperswap_1a',
}
const modelStatusKey = computed(() => MODEL_STATUS_KEY[props.model] ?? 'swapper')

/** 换脸依赖的模型（det/rec + 所选换脸网络）必须**全部就绪**才算可用（修复是可选项，不算）。 */
const modelReady = computed(() => {
  const m = props.status?.models
  if (!m) {return false}
  return [...FACE_MODEL_KEYS, modelStatusKey.value].every((k) => m[k]?.ready)
})

const totalDownloadMb = computed(() => {
  const m = props.status?.models
  if (!m) {return 745}
  const keys = [...FACE_MODEL_KEYS, modelStatusKey.value].filter((k) => !m[k]?.ready)
  const missing = keys.reduce((sum, k) => sum + (m[k]?.downloadMb ?? 0), 0)
  return missing || 745
})
</script>
