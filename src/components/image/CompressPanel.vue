<template>
  <div class="space-y-2.5">
    <!-- 非桌面端守卫：压缩依赖本机 Rust 引擎，Web 端没有对应实现 -->
    <div v-if="!isDesktop" class="bg-warning/10 border border-warning/30 rounded-lg p-2.5">
      <p class="text-[10px] text-warning font-medium mb-1">图片压缩需要桌面端支持</p>
      <p class="text-[10px] text-base-content/60 leading-relaxed">
        压缩调用了本机图像优化引擎（PNG 走 oxipng / imagequant），浏览器端无法执行。
        请在 SuperTool 桌面客户端中使用此功能。
      </p>
    </div>

    <template v-else>
      <!-- 目标格式 -->
      <div>
        <div class="text-[10px] font-medium text-base-content/70 mb-1.5">目标格式</div>
        <div class="grid grid-cols-3 gap-1">
          <button
            v-for="f in FORMATS"
            :key="f.id"
            class="py-1.5 rounded-md text-[10px] transition-colors"
            :class="cfg.targetFormat === f.id
              ? 'bg-primary text-primary-content shadow-sm'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
            :title="f.hint"
            @click="$emit('config', { targetFormat: f.id })"
          >
            {{ f.label }}
          </button>
        </div>
        <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
          {{ currentFormatHint }}
        </p>
      </div>

      <!-- 质量（无损模式下不显示） -->
      <div v-if="!cfg.lossless">
        <div class="flex items-center justify-between mb-1">
          <span class="text-[10px] font-medium text-base-content/70">质量</span>
          <span class="text-[10px] font-mono text-base-content/50">{{ cfg.quality }}%</span>
        </div>
        <input
          type="range" min="1" max="100" step="1" :value="cfg.quality"
          class="range range-primary range-xs w-full"
          @input="$emit('config', { quality: Number(($event.target as HTMLInputElement).value) })"
        />
        <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
          {{ isPngTarget ? 'PNG 低于 100% 启用调色板有损量化（pngquant 同算法），并与无损结果比大小取更小者。' : '越低体积越小；80% 左右通常看不出差别。' }}
        </p>
      </div>

      <!-- 仅无损开关 -->
      <label class="flex items-center gap-2 cursor-pointer">
        <input
          type="checkbox"
          :checked="cfg.lossless"
          class="checkbox checkbox-xs checkbox-primary"
          @change="$emit('config', { lossless: ($event.target as HTMLInputElement).checked })"
        />
        <span class="text-[10px] font-medium">仅无损压缩</span>
      </label>
      <p class="text-[10px] text-base-content/40 -mt-1 leading-relaxed">
        PNG 只做 deflate / 位深 / 调色板优化（像素逐字节不变）；WebP 走无损编码。
      </p>

      <!-- 限制最大尺寸（可选） -->
      <div class="border-t border-base-300 pt-2.5">
        <div class="text-[10px] font-medium text-base-content/70 mb-1.5">最大尺寸（可选，等比缩放）</div>
        <div class="grid grid-cols-2 gap-1.5">
          <label class="flex items-center gap-1">
            <span class="text-[10px] text-base-content/50 shrink-0">宽</span>
            <input
              type="number" min="1" :value="cfg.maxWidth ?? ''" placeholder="不限"
              class="input input-bordered input-xs w-full text-[10px]"
              @change="onLimit('maxWidth', ($event.target as HTMLInputElement).value)"
            />
          </label>
          <label class="flex items-center gap-1">
            <span class="text-[10px] text-base-content/50 shrink-0">高</span>
            <input
              type="number" min="1" :value="cfg.maxHeight ?? ''" placeholder="不限"
              class="input input-bordered input-xs w-full text-[10px]"
              @change="onLimit('maxHeight', ($event.target as HTMLInputElement).value)"
            />
          </label>
        </div>
      </div>

      <!-- 核心保证说明 -->
      <div class="bg-info/10 border border-info/25 rounded-lg p-2">
        <p class="text-[10px] text-base-content/60 leading-relaxed">
          支持 PNG / JPEG / WebP / GIF（含动图）/ BMP / AVIF / TIFF 等格式。
          <span class="font-medium text-info">压缩后若体积没有变小，会自动保留原文件，绝不越压越大。</span>
        </p>
      </div>

      <!-- 压缩结果 -->
      <div v-if="result" class="bg-base-200 rounded-lg p-2.5 space-y-1.5">
        <div class="flex items-center justify-between">
          <span class="text-[10px] font-semibold" :class="result.unchanged ? 'text-base-content/60' : 'text-success'">
            {{ result.unchanged ? '已保留原图' : `压缩完成 · 节省 ${result.savedPercent}%` }}
          </span>
          <span class="badge badge-xs badge-ghost uppercase">{{ result.format }}</span>
        </div>
        <div class="flex items-center justify-between text-[10px] text-base-content/60">
          <span>原图 <span class="font-mono">{{ formatBytes(result.originalBytes) }}</span></span>
          <SvgIcon name="arrowRight" size="10" class="text-base-content/30" />
          <span>结果 <span class="font-mono text-base-content/80">{{ formatBytes(result.compressedBytes) }}</span></span>
        </div>
        <div class="text-[10px] text-base-content/40">{{ result.width }} × {{ result.height }} px</div>
        <p v-if="result.note" class="text-[10px] text-warning/90 leading-relaxed">{{ result.note }}</p>
        <button
          class="btn btn-primary btn-xs w-full gap-1"
          :disabled="running"
          @click="$emit('save')"
        >
          <SvgIcon name="download" size="10" />
          另存压缩结果
        </button>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'CompressPanel' })

import { computed } from 'vue'
import type { ImageCompressConfig } from '@/utils/imageOps'
import type { ImageCompressResult } from '@/utils/tauri-api'

const props = defineProps<{
  cfg: ImageCompressConfig
  result: ImageCompressResult | null
  running: boolean
  isDesktop: boolean
}>()

const emit = defineEmits<{
  (e: 'config', patch: Partial<ImageCompressConfig>): void
  (e: 'run'): void
  (e: 'save'): void
}>()

const FORMATS: { id: string; label: string; hint: string; desc: string }[] = [
  { id: '', label: '原格式', hint: '保持输入图片格式', desc: '保持原格式：PNG 走 oxipng 无损优化 + 可选调色板量化；其他格式按质量重编码。' },
  { id: 'png', label: 'PNG', hint: '无损/有损调色板，支持透明', desc: 'PNG 走 oxipng 无损优化；低于 100% 时再试 imagequant 调色板量化，取更小者。' },
  { id: 'jpeg', label: 'JPEG', hint: '有损、适合照片', desc: '有损压缩，体积通常最小；不支持透明，透明区域合成白底。' },
  { id: 'webp', label: 'WebP', hint: '有损/无损，支持透明', desc: '支持有损与透明，现代浏览器通用，体积通常比 JPEG / PNG 更小。' },
  { id: 'gif', label: 'GIF', hint: '256 色，保留动画', desc: '调色板量化至 256 色；动图逐帧重编码并保留帧延迟与循环。' },
  { id: 'avif', label: 'AVIF', hint: '新一代高压缩比', desc: 'AV1 编码，同画质体积通常比 WebP 更小，但编码较慢。' },
  { id: 'bmp', label: 'BMP', hint: '无压缩位图', desc: 'BMP 几乎无压缩空间，若未变小会保留原图；建议转为 PNG / WebP。' },
  { id: 'tiff', label: 'TIFF', hint: '印刷/存档', desc: 'TIFF 容器，压缩收益有限；若未变小会保留原图。' },
]

const effectiveFormat = computed(() => props.cfg.targetFormat || '原格式')
const isPngTarget = computed(() => effectiveFormat.value === 'png')
const currentFormatHint = computed(
  () => FORMATS.find((f) => f.id === props.cfg.targetFormat)?.desc ?? '',
)

function onLimit(key: 'maxWidth' | 'maxHeight', raw: string) {
  const v = raw.trim()
  if (!v) {
    emit('config', { [key]: null })
    return
  }
  const n = Math.round(Number(v))
  emit('config', { [key]: Number.isFinite(n) && n > 0 ? n : null })
}

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / 1024 / 1024).toFixed(2)} MB`
}
</script>
