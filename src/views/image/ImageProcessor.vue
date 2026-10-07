<template>
  <div class="flex h-full overflow-hidden bg-base-200" style="font-size: 11px;">
    <!-- Left Panel: Controls -->
    <aside class="w-[320px] min-w-[280px] max-w-[320px] border-r border-base-300 bg-base-100 flex flex-col shrink-0 overflow-y-auto">
      <!-- Header -->
      <div class="flex items-center gap-1.5 px-3 pt-3 pb-2 border-b border-base-300">
        <SvgIcon name="image" size="14" class="text-base-content/70" />
        <span class="text-xs font-bold text-base-content">图像处理</span>
      </div>

      <!-- File Selection -->
      <div class="p-3 border-b border-base-300">
        <div
          class="border-2 border-dashed rounded-lg p-3 text-center cursor-pointer transition-all duration-150"
          :class="dragOver ? 'border-primary bg-primary/8 scale-[1.01]' : 'border-base-300 hover:border-primary/40 hover:bg-base-200/50'"
          @dragover.prevent="dragOver = true"
          @dragleave="dragOver = false"
          @drop.prevent="onDrop"
          @click="selectFile"
        >
          <SvgIcon name="upload" size="18" class="text-base-content/30 mb-1" />
          <p class="text-xs text-base-content/50">拖拽图片到此处</p>
          <p class="text-[10px] text-base-content/30 mt-0.5">或点击选择文件</p>
        </div>
        <div v-if="originalPath" class="mt-2 flex items-center gap-1.5 text-[10px] text-base-content/60">
          <SvgIcon name="file" size="10" class="shrink-0" />
          <span class="truncate flex-1">{{ fileName }}</span>
          <button class="btn btn-ghost btn-xs px-1 text-base-content/40 hover:text-error" @click="clearFile" title="清除">
            <SvgIcon name="x" size="10" />
          </button>
        </div>
      </div>

      <!-- Function Selection -->
      <div class="px-3 pt-2.5 pb-1.5">
        <div class="text-[10px] font-semibold text-base-content/50 uppercase tracking-wider mb-1.5">功能选择</div>
        <div class="grid grid-cols-2 gap-1">
          <button
            v-for="fn in functions"
            :key="fn.id"
            class="flex items-center gap-1.5 px-2 py-1.5 rounded-md text-[11px] font-medium transition-colors"
            :class="activeFunction === fn.id ? 'bg-primary text-primary-content shadow-sm' : 'bg-base-200 text-base-content/60 hover:bg-base-300 hover:text-base-content'"
            @click="activeFunction = fn.id"
          >
            <SvgIcon :name="fn.icon" :size="12" class="shrink-0" />
            <span class="truncate">{{ fn.label }}</span>
          </button>
        </div>
      </div>

      <!-- Parameters -->
      <div class="flex-1 px-3 pb-3 space-y-3">
        <div v-if="activeFunction === 'compress'" class="space-y-2.5">
          <div>
            <div class="flex items-center justify-between mb-1">
              <span class="text-[10px] font-medium text-base-content/70">质量</span>
              <span class="text-[10px] font-mono text-base-content/50">{{ quality }}%</span>
            </div>
            <input type="range" min="1" max="100" v-model.number="quality" class="range range-primary range-xs w-full" />
          </div>
          <div>
            <label class="text-[10px] font-medium text-base-content/70 block mb-1">输出格式</label>
            <select v-model="format" class="select select-bordered select-xs w-full text-[11px]">
              <option value="jpeg">JPEG</option>
              <option value="png">PNG</option>
              <option value="webp">WebP</option>
            </select>
          </div>
        </div>

        <div v-if="activeFunction === 'resize'" class="space-y-2.5">
          <div v-if="originalWidth && originalHeight" class="text-[10px] text-base-content/40 flex items-center gap-1">
            <SvgIcon name="maximize" size="9" />
            原始尺寸: {{ originalWidth }} × {{ originalHeight }}
          </div>
          <div class="grid grid-cols-2 gap-2">
            <div>
              <label class="text-[10px] font-medium block mb-1" :class="resizeSource === 'percent' ? 'text-base-content/40' : 'text-base-content/70'">宽度 (px)</label>
              <input type="number" :value="resizeWidth" @input="onResizeWidthInput($event)" class="input input-bordered input-xs w-full text-[11px] bg-transparent" min="1" placeholder="自动" />
            </div>
            <div>
              <label class="text-[10px] font-medium block mb-1" :class="resizeSource === 'percent' ? 'text-base-content/40' : 'text-base-content/70'">高度 (px)</label>
              <input type="number" :value="resizeHeight" @input="onResizeHeightInput($event)" class="input input-bordered input-xs w-full text-[11px] bg-transparent" min="1" placeholder="自动" />
            </div>
          </div>
          <div>
            <div class="flex items-center justify-between mb-1">
              <span class="text-[10px] font-medium" :class="resizeSource === 'dimensions' ? 'text-base-content/40' : 'text-base-content/70'">缩放比例</span>
              <span class="text-[10px] font-mono text-base-content/50">{{ computedPercent }}%</span>
            </div>
            <input type="range" min="1" max="200" :value="computedPercent" @input="onPercentInput($event)" class="range range-primary range-xs w-full" :class="{ 'opacity-50': resizeSource === 'dimensions' }" />
          </div>
          <label class="flex items-center gap-2 cursor-pointer py-0.5">
            <input type="checkbox" v-model="keepAspect" class="checkbox checkbox-xs checkbox-primary" />
            <span class="text-[10px] text-base-content/70">保持宽高比</span>
          </label>
        </div>

        <div v-if="activeFunction === 'convert'" class="space-y-2.5">
          <div>
            <label class="text-[10px] font-medium text-base-content/70 block mb-1">目标格式</label>
            <select v-model="targetFormat" class="select select-bordered select-xs w-full text-[11px]">
              <option value="jpeg">JPEG</option>
              <option value="png">PNG</option>
              <option value="webp">WebP</option>
              <option value="gif">GIF</option>
              <option value="bmp">BMP</option>
            </select>
          </div>
        </div>

        <div v-if="activeFunction === 'crop'" class="space-y-2.5">
          <div class="grid grid-cols-2 gap-2">
            <div>
              <label class="text-[10px] font-medium text-base-content/70 block mb-1">X</label>
              <input type="number" v-model.number="cropX" class="input input-bordered input-xs w-full text-[11px]" min="0" placeholder="0" />
            </div>
            <div>
              <label class="text-[10px] font-medium text-base-content/70 block mb-1">Y</label>
              <input type="number" v-model.number="cropY" class="input input-bordered input-xs w-full text-[11px]" min="0" placeholder="0" />
            </div>
            <div>
              <label class="text-[10px] font-medium text-base-content/70 block mb-1">宽度</label>
              <input type="number" v-model.number="cropW" class="input input-bordered input-xs w-full text-[11px]" min="1" placeholder="宽度" />
            </div>
            <div>
              <label class="text-[10px] font-medium text-base-content/70 block mb-1">高度</label>
              <input type="number" v-model.number="cropH" class="input input-bordered input-xs w-full text-[11px]" min="1" placeholder="高度" />
            </div>
          </div>
        </div>

        <!-- ============ 智能抠图参数 ============ -->
        <div v-if="activeFunction === 'removeBg'" class="space-y-2.5">
          <!-- 依赖未就绪时的引导（比让用户点了才失败友好得多） -->
          <div v-if="rembgAvailable === false" class="bg-warning/10 border border-warning/30 rounded-lg p-2.5">
            <p class="text-[10px] text-warning font-medium mb-1">抠图依赖未安装</p>
            <!-- 引导文案含路径等长串：限高可滚动 + 允许任意位置断行，
                 否则会把侧栏撑破 -->
            <p class="text-[10px] text-base-content/60 leading-relaxed whitespace-pre-line break-all max-h-40 overflow-y-auto">{{ rembgHint }}</p>
            <button
              class="btn btn-warning btn-xs mt-2 w-full"
              :disabled="installingRembg"
              @click="installRembg"
            >
              <span v-if="installingRembg" class="loading loading-spinner loading-xs"></span>
              {{ installingRembg ? '正在安装依赖…' : '一键安装' }}
            </button>
            <p v-if="installingRembg" class="text-[10px] text-base-content/50 mt-1.5 leading-relaxed">
              会先建独立虚拟环境再下载依赖（约 650MB），可能需要几分钟，请保持网络畅通。
            </p>
            <!-- 安装结果：让用户知道装到了哪里（便于排查与清理） -->
            <p v-if="rembgInstallResult" class="text-[10px] text-success/80 mt-1.5 leading-relaxed whitespace-pre-line break-all max-h-32 overflow-y-auto">{{ rembgInstallResult }}</p>
          </div>

          <!-- 模型选择 -->
          <div>
            <label class="block text-[10px] font-medium text-base-content/60 mb-1">
              模型
              <span v-if="currentModelSize" class="text-base-content/40">（首次使用需下载 {{ currentModelSize }}）</span>
            </label>
            <select v-model="bgModel" class="select select-xs select-bordered w-full text-base-content bg-picker-select">
              <option v-for="m in BG_MODELS" :key="m.value" :value="m.value">
                {{ m.label }} — {{ m.size }}
              </option>
            </select>
            <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
              模型越大效果越好但首次下载越久；只想快速试一下可选 u2netp。
            </p>
          </div>

          <!-- 边缘质量 -->
          <label class="flex items-start gap-2 cursor-pointer">
            <input v-model="bgAlphaMatting" type="checkbox" class="checkbox checkbox-xs checkbox-primary mt-0.5" />
            <span class="text-[10px] leading-relaxed">
              <span class="font-medium">精细边缘</span>
              <span class="text-base-content/50 block">发丝、半透明物体边缘更自然，但明显更慢</span>
            </span>
          </label>

          <label class="flex items-start gap-2 cursor-pointer">
            <input v-model="bgOnlyMask" type="checkbox" class="checkbox checkbox-xs checkbox-primary mt-0.5" />
            <span class="text-[10px] leading-relaxed">
              <span class="font-medium">只输出遮罩</span>
              <span class="text-base-content/50 block">得到灰度蒙版，便于后续自己合成</span>
            </span>
          </label>

          <!-- 背景替换（只输出遮罩时无意义，故隐藏） -->
          <div v-if="!bgOnlyMask" class="border-t border-base-300 pt-2.5 space-y-2">
            <label class="flex items-center gap-2 cursor-pointer">
              <input v-model="bgUseColor" type="checkbox" class="checkbox checkbox-xs checkbox-primary" />
              <span class="text-[10px] font-medium">把背景替换为纯色</span>
            </label>
            <div v-if="bgUseColor" class="flex items-center gap-2 pl-6">
              <input v-model.number="bgColorR" type="range" min="0" max="255" class="range range-xs flex-1" />
              <input v-model.number="bgColorG" type="range" min="0" max="255" class="range range-xs flex-1" />
              <input v-model.number="bgColorB" type="range" min="0" max="255" class="range range-xs flex-1" />
              <span
                class="w-6 h-6 rounded border border-base-content/20 shrink-0"
                :style="{ background: `rgb(${bgColorR}, ${bgColorG}, ${bgColorB})` }"
              ></span>
            </div>

            <div class="flex items-center gap-2">
              <button class="btn btn-ghost btn-xs flex-1" @click="pickBgImage">
                {{ bgImagePath ? '更换背景图…' : '用图片做背景…' }}
              </button>
              <button v-if="bgImagePath" class="btn btn-ghost btn-xs" title="清除" @click="bgImagePath = ''">
                <SvgIcon name="x" size="10" />
              </button>
            </div>
            <p v-if="bgImagePath" class="text-[10px] text-base-content/40 truncate" :title="bgImagePath">
              背景图优先于纯色：{{ bgImagePath }}
            </p>
          </div>
        </div>
      </div>

      <!-- Execute Button -->
      <div class="px-3 pb-3 pt-1 border-t border-base-300">
        <!-- 处理中的进度反馈：首次抠图要下 1GB 模型（可能十几分钟），
             只有一个转圈会让用户以为卡死。这里明确显示当前阶段。 -->
        <div v-if="processing" class="mb-2 bg-base-200 rounded-lg px-2.5 py-2">
          <div class="flex items-center gap-1.5 text-[10px] text-base-content/70">
            <span class="loading loading-spinner loading-xs"></span>
            <span class="font-medium">{{ progressPhase ? phaseLabel(progressPhase) : '处理中…' }}</span>
          </div>
          <p
            v-if="progressMessage"
            class="text-[10px] text-base-content/40 mt-0.5 truncate"
            :title="progressMessage"
          >{{ progressMessage }}</p>
          <p
            v-if="activeFunction === 'removeBg' && progressPhase === 'downloading-model'"
            class="text-[10px] text-warning/80 mt-1 leading-relaxed"
          >
            模型较大（{{ currentModelSize }}），下载期间请保持网络畅通。仅需一次，之后会缓存复用。
          </p>
        </div>

        <!-- 主操作 / 取消：处理中时变成"取消"，避免用户只能干等 -->
        <button
          v-if="processing && activeFunction === 'removeBg'"
          class="btn btn-error btn-sm w-full gap-1.5 text-[11px]"
          @click="cancelRemoveBg"
        >
          <SvgIcon name="x" size="12" />
          取消
        </button>
        <button
          v-else
          class="btn btn-primary btn-sm w-full gap-1.5 text-[11px]"
          :disabled="!originalPath || processing"
          @click="processImage"
        >
          <span v-if="processing" class="loading loading-spinner loading-xs"></span>
          <SvgIcon v-else name="zap" size="12" />
          {{ processing ? '处理中...' : (processedPath ? '重新处理' : '执行') }}
        </button>
        <p v-if="errorMsg" class="text-[10px] text-error mt-1 flex items-start gap-1 whitespace-pre-line">
          <SvgIcon name="alertTriangle" size="10" class="mt-0.5 shrink-0" />
          <span>{{ errorMsg }}</span>
        </p>
      </div>
    </aside>

    <!-- Right Panel: Preview -->
    <main class="flex-1 flex flex-col overflow-hidden bg-base-200">
      <!-- Preview Header -->
      <div class="flex items-center justify-between px-4 py-2 bg-base-100 border-b border-base-300 shrink-0">
        <div class="flex items-center gap-2">
          <SvgIcon name="eye" size="12" class="text-base-content/50" />
          <span class="text-[11px] font-medium text-base-content/70">预览</span>
          <span v-if="originalPath" class="text-[10px] text-base-content/40">| {{ fileName }}</span>
        </div>
        <div class="flex items-center gap-1.5">
          <button
            v-if="originalPath && processedPath"
            class="btn btn-ghost btn-xs text-[10px] gap-1"
            :class="{ 'text-primary': viewMode === 'split' }"
            @click="viewMode = 'split'"
            title="对比模式"
          >
            <SvgIcon name="layers" size="12" />
            对比
          </button>
          <button
            v-if="originalPath && processedPath"
            class="btn btn-ghost btn-xs text-[10px] gap-1"
            :class="{ 'text-primary': viewMode === 'result' }"
            @click="viewMode = 'result'"
            title="仅结果"
          >
            <SvgIcon name="checkCircle" size="12" />
            结果
          </button>
          <button
            v-if="processedPath"
            class="btn btn-primary btn-xs text-[10px] gap-1"
            @click="downloadImage"
            title="下载"
          >
            <SvgIcon name="download" size="12" />
            下载
          </button>
        </div>
      </div>

      <!-- Preview Content -->
      <div class="flex-1 flex overflow-hidden">
        <!-- No file selected -->
        <div v-if="!originalPath" class="flex flex-col items-center justify-center w-full h-full text-base-content/30 gap-2">
          <SvgIcon name="image" size="32" class="opacity-20" />
          <span class="text-xs">选择图片开始处理</span>
        </div>

        <!-- Split view (original + processed) -->
        <div v-else-if="viewMode === 'split' && processedPath" class="flex w-full h-full">
          <div class="flex-1 flex flex-col border-r border-base-300">
            <div class="text-[10px] text-base-content/40 px-3 py-1 bg-base-100 border-b border-base-300 shrink-0">原始图片</div>
            <div ref="imgContainerRef2" class="flex-1 flex items-center justify-center p-3 overflow-hidden relative">
              <img
                ref="imgElementRef"
                :src="originalUrl"
                class="max-w-full max-h-full object-contain rounded shadow-sm"
                alt="原始图片"
              />
              <CropOverlay
                v-if="activeFunction === 'crop' && imgDisplayWidth > 0 && imgDisplayHeight > 0"
                :img-natural-width="originalWidth"
                :img-natural-height="originalHeight"
                :img-display-width="imgDisplayWidth"
                :img-display-height="imgDisplayHeight"
                :img-offset-x="imgOffsetX"
                :img-offset-y="imgOffsetY"
                :crop-x="cropX"
                :crop-y="cropY"
                :crop-w="cropW"
                :crop-h="cropH"
                @update:crop-x="(v: number) => cropX = v"
                @update:crop-y="(v: number) => cropY = v"
                @update:crop-w="(v: number) => cropW = v"
                @update:crop-h="(v: number) => cropH = v"
              />
            </div>
          </div>
          <div class="flex-1 flex flex-col">
            <div class="text-[10px] text-base-content/40 px-3 py-1 bg-base-100 border-b border-base-300 shrink-0">处理后图片</div>
            <div class="flex-1 flex items-center justify-center p-3 overflow-hidden">
              <img :src="processedUrl" class="max-w-full max-h-full object-contain rounded shadow-sm" alt="处理后图片" />
            </div>
          </div>
        </div>

        <!-- Single view (original or result) -->
        <div v-else class="flex w-full h-full">
          <div class="flex-1 flex flex-col relative">
            <div v-if="viewMode === 'result' && processedPath" class="text-[10px] text-base-content/40 px-3 py-1 bg-base-100 border-b border-base-300 shrink-0">处理后图片</div>
            <div v-else class="text-[10px] text-base-content/40 px-3 py-1 bg-base-100 border-b border-base-300 shrink-0">原始图片</div>
            <div ref="imgContainerRef" class="flex-1 flex items-center justify-center p-4 overflow-hidden relative">
              <img
                ref="imgElementRef"
                :src="viewMode === 'result' && processedPath ? processedUrl : originalUrl"
                class="max-w-full max-h-full object-contain rounded shadow-sm"
                :alt="viewMode === 'result' && processedPath ? '处理后图片' : '原始图片'"
              />
              <CropOverlay
                v-if="activeFunction === 'crop' && imgDisplayWidth > 0 && imgDisplayHeight > 0"
                :img-natural-width="originalWidth"
                :img-natural-height="originalHeight"
                :img-display-width="imgDisplayWidth"
                :img-display-height="imgDisplayHeight"
                :img-offset-x="imgOffsetX"
                :img-offset-y="imgOffsetY"
                :crop-x="cropX"
                :crop-y="cropY"
                :crop-w="cropW"
                :crop-h="cropH"
                @update:crop-x="(v: number) => cropX = v"
                @update:crop-y="(v: number) => cropY = v"
                @update:crop-w="(v: number) => cropW = v"
                @update:crop-h="(v: number) => cropH = v"
              />
            </div>
          </div>
        </div>
      </div>

      <!-- Status Bar -->
      <div v-if="originalPath || processedPath" class="flex items-center gap-3 px-4 py-1.5 bg-base-100 border-t border-base-300 shrink-0 text-[10px] text-base-content/50">
        <span v-if="originalWidth && originalHeight" class="flex items-center gap-1">
          <SvgIcon name="maximize" size="9" />
          {{ originalWidth }}×{{ originalHeight }}
        </span>
        <span v-if="originalPath && originalSize" class="flex items-center gap-1">
          <SvgIcon name="file" size="9" />
          原始: {{ formatSize(originalSize) }}
        </span>
        <span v-if="processedPath && processedSize" class="flex items-center gap-1">
          <SvgIcon name="file" size="9" />
          处理后: {{ formatSize(processedSize) }}
        </span>
        <span v-if="processedPath && originalSize && processedSize && originalSize > 0" class="text-primary">
          压缩率: {{ ((1 - processedSize / originalSize) * 100).toFixed(1) }}%
        </span>
      </div>
    </main>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'ImageProcessor' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import CropOverlay from '@/components/CropOverlay.vue'
import { ref, computed, onMounted, onUnmounted, watch, nextTick } from 'vue'
import { invoke } from '@tauri-apps/api/core'
// 统一层：桌面端走 invoke、Web 端走 HTTP，并统一错误形态。
// 图片处理是桌面端专属功能，走统一层可获得一致的错误处理与降级提示。
import { getTauriAPI } from '@/utils/tauri-api'
import { open } from '@tauri-apps/plugin-dialog'
// 注意：不再直接用 convertFileSrc —— 它在 Web 端不存在，会抛异常。
// 统一走 resolveImageUrl（桌面端 asset 协议 / Web 端 data URL）。
import { resolveImageUrl } from './imageUrl'
import { isTauri } from '@/utils/tauri-api'
import { copyFile, stat } from '@tauri-apps/plugin-fs'
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow'

// ============ Tauri 原生拖拽监听（v2 中 DOM drop 拿不到文件路径） ============

let unlistenDragDrop: (() => void) | undefined
/** 抠图进度事件的取消监听句柄。 */
let unlistenRemoveBgProgress: (() => void) | undefined

onMounted(async () => {
  try {
    const win = getCurrentWebviewWindow()
    unlistenDragDrop = await win.onDragDropEvent(({ payload }) => {
      if (payload.type === 'drop' && payload.paths?.length > 0) {
        loadFile(payload.paths[0])
      }
    })
  } catch { /* 非 Tauri 环境（浏览器调试） */ }

  // 订阅抠图进度：后端在下载/加载模型等阶段推送，避免长任务期间只有一个转圈
  try {
    const { listen } = await import('@tauri-apps/api/event')
    unlistenRemoveBgProgress = await listen('remove-bg-progress', (e: any) => {
      progressPhase.value = e?.payload?.phase || ''
      progressMessage.value = e?.payload?.message || ''
    })
  } catch { /* 非 Tauri 环境 */ }

  // 抠图依赖检查（未安装时界面给出引导，而不是等用户点了才报错）
  checkRembg()
})

// ============ Cleanup ============

onUnmounted(() => {
  unlistenDragDrop?.()
  unlistenRemoveBgProgress?.()
  invoke('clean_temp_dir', { maxAgeHours: 24 }).catch(() => {})
})

// ============ State ============

const originalPath = ref('')
const processedPath = ref('')
const processedKey = ref(0) // bump on each successful process to bust browser cache
/** Web 端选中的浏览器 File 对象（走纯前端 Canvas 处理，不依赖后端） */
const browserFile = ref<File | null>(null)
/** Web 端处理结果的 blob URL */
const browserResultUrl = ref('')
const originalSize = ref(0)
const processedSize = ref(0)
const originalWidth = ref(0)
const originalHeight = ref(0)
const processing = ref(false)
const errorMsg = ref('')
const dragOver = ref(false)
const viewMode = ref<'split' | 'result'>('split')

// Image container for crop overlay measurement
const imgContainerRef = ref<HTMLDivElement>()
const imgContainerRef2 = ref<HTMLDivElement>()
const imgElementRef = ref<HTMLImageElement>()
const imgDisplayWidth = ref(0)
const imgDisplayHeight = ref(0)
const imgOffsetX = ref(0)
const imgOffsetY = ref(0)

const activeFunction = ref('compress')

// ============ 智能抠图（去背景）状态 ============

/** 服务端推送的处理阶段（`remove-bg-progress` 事件）。 */
const progressPhase = ref('')
/** 阶段附带的可读消息。 */
const progressMessage = ref('')

/** 模型选择。默认 bria-rmbg（质量最好，但模型约 1GB，首次下载慢）。 */
const bgModel = ref('bria-rmbg')
/** alpha matting：发丝/半透明边缘更精细，但明显更慢。 */
const bgAlphaMatting = ref(false)
/** 只输出遮罩（灰度图）。 */
const bgOnlyMask = ref(false)
/** 是否把背景替换成纯色。 */
const bgUseColor = ref(false)
const bgColorR = ref(255)
const bgColorG = ref(255)
const bgColorB = ref(255)
/** 背景替换为图片的路径（优先级高于纯色）。 */
const bgImagePath = ref('')

/** rembg 环境状态：未安装时界面给出引导与一键安装。 */
const rembgAvailable = ref<boolean | null>(null)
const rembgHint = ref('')
const installingRembg = ref(false)
/** 安装成功后的结果（含安装位置），供用户确认与排查。 */
const rembgInstallResult = ref('')

/** 可选模型（label 用于展示，value 传给后端；size 用于提示下载量）。 */
const BG_MODELS = [
  { value: 'bria-rmbg', label: 'bria-rmbg（质量最好）', size: '约 1GB' },
  { value: 'u2net', label: 'u2net（均衡）', size: '约 176MB' },
  { value: 'u2netp', label: 'u2netp（最快，体积最小）', size: '约 5MB' },
  { value: 'isnet-general-use', label: 'isnet（通用场景）', size: '约 176MB' },
  { value: 'u2net_human_seg', label: 'u2net（人像专用）', size: '约 176MB' },
  { value: 'isnet-anime', label: 'isnet（动漫专用）', size: '约 176MB' },
]

/** 进度阶段的中文描述。 */
function phaseLabel(phase: string): string {
  switch (phase) {
    case 'starting': return '正在启动…'
    case 'downloading-model': return '正在下载 AI 模型'
    case 'loading-model': return '正在加载模型'
    case 'error': return '出错了'
    case 'done': return '完成'
    default: return '处理中…'
  }
}

/** 当前模型提示（首用需下载，量级较大）。 */
const currentModelSize = computed(() => {
  const m = BG_MODELS.find((x) => x.value === bgModel.value)
  return m ? m.size : ''
})

/** 查询 rembg 环境是否可用（不可用时给出安装引导）。 */
async function checkRembg() {
  try {
    const st = await getTauriAPI().rembgStatus()
    rembgAvailable.value = st.available
    rembgHint.value = st.hint || ''
  } catch (e) {
    // 查询失败视为"未知"，不阻塞用户（真正处理时后端还会再报一次）
    rembgAvailable.value = null
  }
}

/** 一键安装 rembg（耗时可能很久）。 */
async function installRembg() {
  if (installingRembg.value) { return }
  installingRembg.value = true
  errorMsg.value = ''
  rembgInstallResult.value = ''
  try {
    const detail = await getTauriAPI().rembgInstall()
    rembgInstallResult.value = detail || ''
    await checkRembg()
    // 装完若仍不可用，说明安装有问题 —— 把详情留在引导区里，别让用户一脸茫然
    if (rembgAvailable.value === false && detail) {
      errorMsg.value = '依赖已下载但未通过校验，详情见上方提示。'
    }
  } catch (e: any) {
    errorMsg.value = e?.message || String(e)
  } finally {
    installingRembg.value = false
  }
}

/** 取消正在进行的抠图。 */
async function cancelRemoveBg() {
  await getTauriAPI().removeBgCancel()
}

/** 选背景图（桌面端走文件选择器）。 */
async function pickBgImage() {
  if (!isTauri()) { return }
  const { open } = await import('@tauri-apps/plugin-dialog')
  const selected = await open({
    multiple: false,
    filters: [{ name: '图片', extensions: ['jpg', 'jpeg', 'png', 'webp', 'bmp'] }],
  })
  if (selected) { bgImagePath.value = selected as string }
}

// Compress params
const quality = ref(80)
const format = ref('jpeg')

// Resize params
const resizeWidth = ref(0)
const resizeHeight = ref(0)
const percent = ref(100)
const keepAspect = ref(true)

// Resize linkage
const resizeSource = ref<'dimensions' | 'percent'>('dimensions')
const updatingResize = ref(false)

function onResizeWidthInput(e: Event) {
  if (updatingResize.value) {return}
  const val = Number((e.target as HTMLInputElement).value)
  if (isNaN(val) || val < 0) {return}
  updatingResize.value = true
  resizeSource.value = 'dimensions'
  resizeWidth.value = val
  if (val > 0 && originalWidth.value > 0) {
    percent.value = Math.round((val / originalWidth.value) * 100)
    if (keepAspect.value && originalHeight.value > 0) {
      resizeHeight.value = Math.round(originalHeight.value * val / originalWidth.value)
    }
  }
  updatingResize.value = false
}

function onResizeHeightInput(e: Event) {
  if (updatingResize.value) {return}
  const val = Number((e.target as HTMLInputElement).value)
  if (isNaN(val) || val < 0) {return}
  updatingResize.value = true
  resizeSource.value = 'dimensions'
  resizeHeight.value = val
  if (val > 0 && originalHeight.value > 0) {
    percent.value = Math.round((val / originalHeight.value) * 100)
    if (keepAspect.value && originalWidth.value > 0) {
      resizeWidth.value = Math.round(originalWidth.value * val / originalHeight.value)
    }
  }
  updatingResize.value = false
}

function onPercentInput(e: Event) {
  if (updatingResize.value) {return}
  const val = Number((e.target as HTMLInputElement).value)
  if (isNaN(val) || val < 0) {return}
  updatingResize.value = true
  resizeSource.value = 'percent'
  percent.value = val
  if (originalWidth.value > 0) {
    resizeWidth.value = Math.round(originalWidth.value * val / 100)
  }
  if (originalHeight.value > 0) {
    resizeHeight.value = Math.round(originalHeight.value * val / 100)
  }
  updatingResize.value = false
}

const computedPercent = computed(() => {
  if (resizeWidth.value > 0 && originalWidth.value > 0) {
    return Math.round((resizeWidth.value / originalWidth.value) * 100)
  }
  return percent.value
})

// Convert params
const targetFormat = ref('png')

// Crop params
const cropX = ref(0)
const cropY = ref(0)
const cropW = ref(0)
const cropH = ref(0)

// ============ Computed ============

const fileName = computed(() => {
  if (!originalPath.value) {return ''}
  const parts = originalPath.value.replace(/\\/g, '/').split('/')
  return parts[parts.length - 1] || ''
})

/**
 * 图片 URL：桌面端走 Tauri asset 协议，Web 端走 data URL。
 * 原来是同步 computed + convertFileSrc，在 Web 端（无 __TAURI_INTERNALS__）
 * 会直接抛异常导致预览不可用，故改为 watch + 异步解析。
 */
const originalUrl = ref('')
const processedUrl = ref('')

watch([originalPath, processedPath, processedKey], async () => {
  // Web 端纯前端处理：URL 由 processInBrowser 直接写入（blob URL），
  // 不能被后端的 resolveImageUrl 覆盖（processedPath 只是 UI 标记，不是真实路径）。
  if (browserFile.value) {return}
  // 原图
  originalUrl.value = originalPath.value ? await resolveImageUrl(originalPath.value) : ''
  // 处理结果（processedKey 变化用于强制刷新同路径缓存）
  if (processedPath.value) {
    const url = await resolveImageUrl(processedPath.value)
    processedUrl.value = url ? `${url}${url.startsWith('data:') ? '' : `?k=${processedKey.value}`}` : ''
  } else {
    processedUrl.value = ''
  }
}, { immediate: true })

// ============ Functions ============

const functions = [
  { id: 'compress', label: '压缩', icon: 'compress' },
  { id: 'resize', label: '尺寸调整', icon: 'maximize' },
  { id: 'convert', label: '格式转换', icon: 'refresh' },
  { id: 'crop', label: '裁剪', icon: 'crop' },
  { id: 'removeBg', label: '智能抠图', icon: 'sparkles' },
]

// ============ Methods ============

async function selectFile() {
  // Web 端没有 Tauri dialog：直接触发浏览器原生 <input type=file>，
  // 用户选中后同样能拿到可预览的 URL（浏览器里用 blob URL）。
  if (!isTauri()) {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = 'image/*'
    input.onchange = () => {
      const f = input.files?.[0]
      if (f) { loadBrowserFile(f) }
    }
    input.click()
    return
  }
  try {
    const selected = await open({
      multiple: false,
      filters: [{ name: '图片', extensions: ['jpg', 'jpeg', 'png', 'webp', 'gif', 'bmp'] }],
    })
    if (selected) {
      loadFile(selected as string)
    }
  } catch (e: any) {
    console.error('Failed to open file dialog:', e)
  }
}

/**
 * Web 端：浏览器 File 对象 → blob URL 预览，并用 Canvas 做本地处理。
 * 走这条路径时完全不依赖后端（浏览器本身就能压缩/缩放/转格式/裁剪）。
 */
function loadBrowserFile(file: File) {
  clearFile()
  browserFile.value = file
  originalPath.value = file.name          // 仅作为"已选择"的标记与文件名展示
  originalUrl.value = URL.createObjectURL(file)
  originalSize.value = file.size
  viewMode.value = 'split'
  const img = new Image()
  img.onload = () => {
    originalWidth.value = img.naturalWidth
    originalHeight.value = img.naturalHeight
  }
  img.src = originalUrl.value
}

function onDrop(event: DragEvent) {
  dragOver.value = false
  const files = event.dataTransfer?.files
  if (files && files.length > 0) {
    const file = files[0]
    // Tauri 里拖拽拿到的 File 带 path；Web 端没有 path，但有 File 本体，
    // 可直接走浏览器 Canvas 处理（不再报"拖拽不支持"）。
    const path = (file as any).path
    if (path) {
      loadFile(path)
    } else if (!isTauri() && file.type.startsWith('image/')) {
      loadBrowserFile(file)
    } else {
      errorMsg.value = '请使用文件选择按钮选择图片（拖拽在 Tauri 中可能不支持路径读取）'
    }
  }
}

function loadFile(path: string) {
  originalPath.value = path
  processedPath.value = ''
  originalSize.value = 0
  processedSize.value = 0
  originalWidth.value = 0
  originalHeight.value = 0
  errorMsg.value = ''
  viewMode.value = 'split'
  // Try to get file size
  getFileSize(path)
  // Get original dimensions via Image
  getOriginalDimensions(path)
}

async function getOriginalDimensions(path: string) {
  // 用同一套 URL 解析（Web 端 data URL 也能被 Image 加载）
  const url = await resolveImageUrl(path)
  if (!url) {return}
  const img = new Image()
  img.onload = () => {
    originalWidth.value = img.naturalWidth
    originalHeight.value = img.naturalHeight
  }
  img.onerror = () => {}
  img.src = url
}

async function getFileSize(path: string) {
  try {
    const info = await stat(path)
    originalSize.value = Number(info.size)
  } catch {
    // ignore, size fetching is optional
  }
}

function clearFile() {
  // 释放 Web 端的 blob URL（原图与结果图各一个），避免内存泄漏
  if (browserResultUrl.value) {URL.revokeObjectURL(browserResultUrl.value)}
  if (browserFile.value && (originalUrl.value || '').startsWith('blob:')) {
    URL.revokeObjectURL(originalUrl.value)
  }
  browserResultUrl.value = ''
  browserFile.value = null
  originalPath.value = ''
  processedPath.value = ''
  originalUrl.value = ''
  processedUrl.value = ''
  originalSize.value = 0
  processedSize.value = 0
  originalWidth.value = 0
  originalHeight.value = 0
  errorMsg.value = ''
}

async function processImage() {
  // Web 端选了浏览器文件：走纯前端 Canvas 处理（浏览器本身具备全部所需能力）
  if (!isTauri() && browserFile.value) {
    await processInBrowser()
    return
  }
  if (!originalPath.value || processing.value) {return}
  processing.value = true
  errorMsg.value = ''
  processedPath.value = ''
  // 清理上一次的进度提示（否则会残留"正在下载模型"误导用户）
  progressPhase.value = ''
  progressMessage.value = ''

  try {
    const api = getTauriAPI()
    let result: string = ''

    switch (activeFunction.value) {
      case 'compress':
        result = await api.imageCompress(originalPath.value, quality.value, format.value)
        break

      case 'resize':
        result = await api.imageResize(
          originalPath.value,
          // null 而非 0：0 是无效尺寸，null 才是"未设置"
          resizeWidth.value > 0 ? resizeWidth.value : null,
          resizeHeight.value > 0 ? resizeHeight.value : null,
          keepAspect.value,
          // 只在用户明确使用百分比（且没填宽高）时才传，与原有语义一致
          (resizeWidth.value <= 0 && resizeHeight.value <= 0) ? percent.value : undefined,
        )
        break

      case 'convert':
        result = await api.imageConvert(originalPath.value, targetFormat.value)
        break

      case 'crop':
        result = await api.imageCrop(
          originalPath.value,
          cropX.value,
          cropY.value,
          cropW.value,
          cropH.value,
        )
        break

      case 'removeBg':
        result = await api.imageRemoveBg(originalPath.value, {
          model: bgModel.value || undefined,
          alphaMatting: bgAlphaMatting.value || undefined,
          onlyMask: bgOnlyMask.value || undefined,
          bgColor: bgUseColor.value
            ? [bgColorR.value, bgColorG.value, bgColorB.value, 255]
            : undefined,
          bgImage: bgImagePath.value || undefined,
        })
        break
    }

    processedPath.value = result
    processedKey.value++
    // Try to get processed file size
    await getProcessedFileSize(result)
  } catch (e: any) {
    errorMsg.value = e?.message || String(e) || '处理失败'
    console.error('Image processing error:', e)
  } finally {
    processing.value = false
  }
}

/** MIME → 扩展名（Web 端生成结果文件名用） */
function extOfMime(mime: string): string {
  if (mime === 'image/jpeg') {return 'jpg'}
  if (mime === 'image/webp') {return 'webp'}
  return 'png'
}

/**
 * Web 端处理：浏览器 File → Canvas → Blob URL。
 * 覆盖压缩/尺寸调整/格式转换/裁剪（抠图需模型，Web 端不做）。
 */
async function processInBrowser() {
  const file = browserFile.value
  if (!file || processing.value) {return}
  processing.value = true
  errorMsg.value = ''
  try {
    const bmp = await createImageBitmap(file)
    let sx = 0
    let sy = 0
    let sw = bmp.width
    let sh = bmp.height
    let outW = bmp.width
    let outH = bmp.height
    let mime = 'image/png'
    let outQuality = 0.92

    switch (activeFunction.value) {
      case 'compress': {
        outQuality = Math.min(1, Math.max(0.05, quality.value / 100))
        const f = (format.value || 'JPEG').toLowerCase()
        mime = f === 'jpeg' || f === 'jpg' ? 'image/jpeg' : f === 'webp' ? 'image/webp' : 'image/png'
        break
      }
      case 'resize': {
        const keep = keepAspect.value
        const w = resizeWidth.value
        const h = resizeHeight.value
        if (w > 0 && h > 0 && keep) {
          const r = Math.min(w / bmp.width, h / bmp.height)
          outW = Math.max(1, Math.round(bmp.width * r))
          outH = Math.max(1, Math.round(bmp.height * r))
        } else if (w > 0 && h > 0) {
          outW = w; outH = h
        } else if (w > 0) {
          outW = w; outH = Math.max(1, Math.round(bmp.height * (w / bmp.width)))
        } else if (h > 0) {
          outH = h; outW = Math.max(1, Math.round(bmp.width * (h / bmp.height)))
        } else if (percent.value > 0) {
          outW = Math.max(1, Math.round(bmp.width * percent.value / 100))
          outH = Math.max(1, Math.round(bmp.height * percent.value / 100))
        }
        break
      }
      case 'convert': {
        const f = (targetFormat.value || 'PNG').toLowerCase()
        // 浏览器 canvas.toBlob 只支持 jpeg/png/webp；gif/bmp 无法在前端编码。
        // 不静默回退（否则用户选了 BMP 却拿到 PNG 会困惑），明确告知走桌面端。
        if (f === 'gif' || f === 'bmp') {
          throw new Error(`浏览器端不支持导出 ${f.toUpperCase()}，请在桌面端使用该格式`)
        }
        mime = f === 'jpeg' || f === 'jpg' ? 'image/jpeg' : f === 'webp' ? 'image/webp' : 'image/png'
        break
      }
      case 'crop': {
        sx = Math.max(0, Math.round(cropX.value))
        sy = Math.max(0, Math.round(cropY.value))
        sw = Math.max(1, Math.round(cropW.value))
        sh = Math.max(1, Math.round(cropH.value))
        outW = sw; outH = sh
        break
      }
      case 'removeBg':
        throw new Error('智能抠图需要后端模型支持，请在桌面端使用')
    }

    const canvas = document.createElement('canvas')
    canvas.width = outW
    canvas.height = outH
    const ctx = canvas.getContext('2d')
    if (!ctx) {throw new Error('无法创建 Canvas 上下文')}
    if (mime === 'image/jpeg') {
      // JPEG 不支持透明：先铺白底，避免透明区域变黑
      ctx.fillStyle = '#ffffff'
      ctx.fillRect(0, 0, outW, outH)
    }
    ctx.drawImage(bmp, sx, sy, sw, sh, 0, 0, outW, outH)
    bmp.close?.()

    const blob: Blob | null = await new Promise(resolve =>
      canvas.toBlob(resolve, mime, outQuality))
    if (!blob) {throw new Error('图片编码失败')}

    if (browserResultUrl.value) {URL.revokeObjectURL(browserResultUrl.value)}
    browserResultUrl.value = URL.createObjectURL(blob)
    processedUrl.value = browserResultUrl.value
    processedSize.value = blob.size
    // processedPath 是"已有处理结果"的标记，模板有 7 处 UI 依赖它
    // （对比/结果切换、下载按钮、分栏视图、底部信息栏）。Web 端没有真实文件路径，
    // 但必须给它一个非空值，否则所有结果相关 UI 都不渲染。
    processedPath.value = `${file.name.replace(/\.\w+$/, '')}_processed.${extOfMime(mime)}`
    viewMode.value = 'split'
    processedKey.value++
  } catch (e: any) {
    errorMsg.value = e?.message || String(e) || '处理失败'
  } finally {
    processing.value = false
  }
}

async function getProcessedFileSize(path: string) {
  try {
    const info = await stat(path)
    processedSize.value = Number(info.size)
  } catch {
    // ignore
  }
}

async function downloadImage() {
  if (!processedPath.value) {return}
  // Web 端：浏览器直接下载 blob（没有 Tauri save 对话框与文件系统）
  if (!isTauri()) {
    if (!browserResultUrl.value) {return}
    const a = document.createElement('a')
    a.href = browserResultUrl.value
    a.download = processedPath.value
    document.body.appendChild(a)
    a.click()
    document.body.removeChild(a)
    return
  }
  try {
    const { save } = await import('@tauri-apps/plugin-dialog')
    // 正确处理文件名：在扩展名前插入 _processed
    const baseName = fileName.value.replace(/\.\w+$/, '')
    // 扩展名以处理结果的真实格式为准（如 PNG 压成 JPEG 时不应再叫 .png）
    const procName = processedPath.value.split(/[\\/]/).pop() || ''
    const ext = procName.match(/\.(\w+)$/)?.[1] || 'png'
    const destPath = await save({
      defaultPath: `${baseName}_processed.${ext}`,
      filters: [{ name: '图片', extensions: ['jpg', 'jpeg', 'png', 'webp', 'gif', 'bmp'] }],
    })
    if (destPath) {
      await copyFile(processedPath.value, destPath as string)
      errorMsg.value = ''
    }
  } catch (e: any) {
    console.error('Download failed:', e)
    errorMsg.value = '下载失败: ' + (e?.message || String(e))
  }
}

function formatSize(bytes: number): string {
  if (bytes === 0) {return '0 B'}
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1)
  return (bytes / Math.pow(1024, i)).toFixed(i > 0 ? 1 : 0) + ' ' + units[i]
}

// ============ Image display measurement for crop overlay ============

function measureImage() {
  const img = imgElementRef.value
  if (!img || !img.complete || img.naturalWidth === 0) { return }
  imgDisplayWidth.value = img.clientWidth
  imgDisplayHeight.value = img.clientHeight
  const container = viewMode.value === 'split' ? imgContainerRef2.value : imgContainerRef.value
  if (container) {
    const containerRect = container.getBoundingClientRect()
    const imgRect = img.getBoundingClientRect()
    imgOffsetX.value = imgRect.left - containerRect.left
    imgOffsetY.value = imgRect.top - containerRect.top
  }
}

// Watch for image load to measure
watch(originalUrl, (url) => {
  if (url) {
    nextTick(() => {
      const img = imgElementRef.value
      if (img) {
        img.onload = () => measureImage()
        if (img.complete) { measureImage() }
      }
    })
  } else {
    imgDisplayWidth.value = 0
    imgDisplayHeight.value = 0
    cropX.value = 0
    cropY.value = 0
    cropW.value = 0
    cropH.value = 0
  }
})

// Resize observer to re-measure when container resizes
let resizeObserver: ResizeObserver | null = null

watch([imgContainerRef, imgContainerRef2, viewMode], () => {
  resizeObserver?.disconnect()
  const el = viewMode.value === 'split' ? imgContainerRef2.value : imgContainerRef.value
  if (el) {
    resizeObserver = new ResizeObserver(() => {
      if (originalUrl.value) { measureImage() }
    })
    resizeObserver.observe(el)
  }
})

onUnmounted(() => {
  resizeObserver?.disconnect()
})
</script>

<style scoped>
/* 模型下拉：显式继承主题文字色。
   项目里 select 默认靠继承父级 color，父级配色异常时会变得不可读；
   这里显式声明主题变量，保证任何主题下文字都清晰。
   字号用具名 class 而非 Tailwind 任意值类（`text-[10px]` 曾出现被压缩失效）。 */
.bg-picker-select {
  font-size: 10px;
  color: var(--color-base-content, #1f2937);
}
.bg-picker-select option {
  color: var(--color-base-content, #1f2937);
  background: var(--color-base-100, #ffffff);
}
</style>
