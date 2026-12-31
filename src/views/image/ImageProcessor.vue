<template>
  <div class="flex h-full overflow-hidden bg-base-200" style="font-size: 11px;">
    <!-- Left Panel: Controls -->
    <aside class="w-[320px] min-w-[280px] max-w-[320px] border-r border-base-300 bg-base-100 flex flex-col shrink-0">
      <!-- Header -->
      <div class="flex items-center gap-1.5 px-3 pt-3 pb-2 border-b border-base-300 shrink-0">
        <SvgIcon name="image" size="14" class="text-base-content/70" />
        <span class="text-xs font-bold text-base-content">图像处理</span>
        <span v-if="sourceName" class="text-[10px] text-base-content/40 truncate ml-auto max-w-[120px]" :title="sourceName">
          {{ sourceName }}
        </span>
      </div>

      <!-- File Selection -->
      <div class="p-3 border-b border-base-300 shrink-0">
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
        <div v-if="sourceName" class="mt-2 flex items-center gap-1.5 text-[10px] text-base-content/60">
          <SvgIcon name="file" size="10" class="shrink-0" />
          <span class="truncate flex-1">{{ sourceName }}</span>
          <button class="btn btn-ghost btn-xs px-1 text-base-content/40 hover:text-error" title="清除" @click="clearFile">
            <SvgIcon name="x" size="10" />
          </button>
        </div>
      </div>

      <!-- Tool Tabs -->
      <div class="px-3 pt-2.5 pb-1.5 shrink-0">
        <div class="text-[10px] font-semibold text-base-content/50 uppercase tracking-wider mb-1.5">工具</div>
        <div class="grid grid-cols-2 gap-1">
          <button
            v-for="tl in TOOLS"
            :key="tl.id"
            class="flex items-center gap-1.5 px-2 py-1.5 rounded-md text-[11px] font-medium transition-colors"
            :class="activeTool === tl.id
              ? 'bg-primary text-primary-content shadow-sm'
              : 'bg-base-200 text-base-content/60 hover:bg-base-300 hover:text-base-content'"
            :disabled="tl.needsImage && !hasImage"
            :title="tl.hint"
            @click="switchTool(tl.id)"
          >
            <SvgIcon :name="tl.icon" :size="12" class="shrink-0" />
            <span class="truncate">{{ tl.label }}</span>
          </button>
        </div>
      </div>

      <!-- Parameters -->
      <div class="flex-1 overflow-y-auto px-3 pb-3 space-y-3">
        <!-- ============ 换背景 ============ -->
        <div v-if="activeTool === 'background'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <template v-else>
            <!-- 抠图联动提示：换背景的前提通常是先把主体抠出来 -->
            <div v-if="!cutoutDone" class="bg-info/10 border border-info/25 rounded-lg p-2.5 mb-2.5">
              <p class="text-[10px] text-base-content/70 leading-relaxed">
                当前图片还是完整原图。若只想替换**主体**的背景，建议先去
                <button class="link link-primary" @click="activeTool = 'cutout'">智能抠图</button>
                抠出主体。
              </p>
            </div>
            <BackgroundPanel
              :bg="editor.state.value.background"
              :bg-image-name="bgImageName"
              @commit="onBgCommit"
              @live="onBgLive"
              @pick-image="pickBackgroundImage"
            />
          </template>
        </div>

        <!-- ============ 智能消除 / 扩图 ============ -->
        <div v-else-if="activeTool === 'erase'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <ErasePanel
            v-else
            :mode="eraseMode"
            :brush-size="eraseBrushSize"
            :expand="eraseExpand"
            :running="eraseRunning"
            :progress-message="eraseProgressMessage"
            :done-message="eraseDoneMessage"
            :status="aiStatus"
            :downloading="eraseDownloading"
            @mode="onEraseMode"
            @brush-size="eraseBrushSize = $event"
            @expand="eraseExpand = $event"
            @run="runErase"
            @cancel="cancelErase"
            @ensure-model="ensureAiModel('lama')"
          />
        </div>

        <!-- ============ AI 换脸 ============ -->
        <div v-else-if="activeTool === 'faceswap'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <FaceSwapPanel
            v-else
            :source-preview="swapSourcePreview"
            :source-base64="swapSourceBase64"
            :running="swapRunning"
            :progress-message="swapProgressMessage"
            :done-message="swapDoneMessage"
            :status="aiStatus"
            :downloading="eraseDownloading"
            v-model:model="swapModel"
            @pick-source="pickSwapSource"
            @run="runSwap"
            @cancel="cancelSwap"
            @ensure-model="ensureAiModel('face-hyperswap_1a')"
            @ensure-face-model="ensureAiModel"
          />
        </div>

        <!-- ============ 旋转翻转 ============ -->
        <div v-else-if="activeTool === 'geometry'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <GeometryPanel v-else :t="editor.state.value.transform" @commit="onGeomCommit" />
        </div>

        <!-- ============ 滤镜 ============ -->
        <div v-else-if="activeTool === 'filter'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <FilterPanel
            v-else
            :f="editor.state.value.filters"
            @commit="onFilterCommit"
            @live="onFilterLive"
          />
        </div>

        <!-- ============ 水印 ============ -->
        <div v-else-if="activeTool === 'watermark'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <WatermarkPanel
            v-else
            :wm="editor.state.value.watermark"
            :image-name="watermarkImageName"
            @commit="onWatermarkCommit"
            @live="onWatermarkLive"
            @pick-image="pickWatermarkImage"
          />
        </div>

        <!-- ============ 智能抠图 ============ -->
        <div v-else-if="activeTool === 'cutout'" class="space-y-2.5">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <template v-else>
            <!-- 方式切换：一键抠图（rembg）/ 涂抹抠图（SAM 点选） -->
            <div>
              <label class="block text-[10px] font-medium text-base-content/60 mb-1">抠图方式</label>
              <div class="grid grid-cols-2 gap-1.5">
                <button
                  class="btn btn-xs"
                  :class="cutoutMode === 'auto' ? 'btn-primary' : 'btn-ghost bg-base-200'"
                  title="AI 自动识别主体（整图分割）"
                  @click="cutoutMode = 'auto'"
                >
                  自动识别
                </button>
                <button
                  class="btn btn-xs"
                  :class="cutoutMode === 'sam' ? 'btn-primary' : 'btn-ghost bg-base-200'"
                  title="在图上点选要抠出的部分，可加正/负样本"
                  @click="cutoutMode = 'sam'"
                >
                  点选涂抹
                </button>
              </div>
              <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
                {{ cutoutMode === 'auto'
                  ? '自动识别整个主体，适合单人/单物体'
                  : '点选指定部分（右键排除），适合复杂画面里挑一个目标' }}
              </p>
            </div>

            <!-- ===== 涂抹抠图（SAM）===== -->
            <template v-if="cutoutMode === 'sam'">
              <div
                v-if="aiStatus && !aiStatus.runtime"
                class="bg-warning/10 border border-warning/30 rounded-lg p-2.5"
              >
                <p class="text-[10px] text-warning font-medium mb-1">AI 推理环境未安装</p>
                <p class="text-[10px] text-base-content/60 leading-relaxed">
                  可点下方「一键安装」装好运行环境（与一键抠图共用）。
                </p>
              </div>
              <div
                v-else-if="aiStatus && !aiStatus.models?.sam?.ready"
                class="bg-info/10 border border-info/25 rounded-lg p-2.5"
              >
                <p class="text-[10px] text-base-content/70 leading-relaxed mb-2">
                  需要下载分割模型 MobileSAM（约 {{ aiStatus.models?.sam?.downloadMb || 11 }}MB，很小）。
                </p>
                <button
                  class="btn btn-info btn-xs w-full"
                  :disabled="eraseDownloading"
                  @click="ensureAiModel('sam')"
                >
                  <span v-if="eraseDownloading" class="loading loading-spinner loading-xs"></span>
                  {{ eraseDownloading ? '正在下载…' : '下载模型' }}
                </button>
              </div>
              <template v-else>
                <div class="flex items-center justify-between">
                  <span class="text-[10px] text-base-content/60">
                    已标记 <span class="font-medium">{{ samPoints.length }}</span> 个点
                  </span>
                  <button
                    v-if="samPoints.length"
                    class="btn btn-ghost btn-xs text-[10px]"
                    @click="clearSamPoints"
                  >
                    清除标记
                  </button>
                </div>
                <p class="text-[10px] text-base-content/40 leading-relaxed">
                  左键点主体（绿色 +），右键点要排除的部分（红色 −）。多点几下更准。
                </p>
                <button
                  class="btn btn-primary btn-xs w-full"
                  :disabled="samRunning || samPoints.length === 0"
                  @click="runSamCutout"
                >
                  <span v-if="samRunning" class="loading loading-spinner loading-xs"></span>
                  {{ samRunning ? '正在分割…' : '开始抠图' }}
                </button>
              </template>
            </template>

            <!-- ===== 一键抠图（rembg）===== -->
            <template v-else>
            <!-- 依赖未就绪时的引导 -->
            <div v-if="rembgAvailable === false" class="bg-warning/10 border border-warning/30 rounded-lg p-2.5">
              <p class="text-[10px] text-warning font-medium mb-1">抠图依赖未安装</p>
              <p class="text-[10px] text-base-content/60 leading-relaxed whitespace-pre-line break-all max-h-40 overflow-y-auto">{{ rembgHint }}</p>
              <button class="btn btn-warning btn-xs mt-2 w-full" :disabled="installingRembg" @click="installRembg">
                <span v-if="installingRembg" class="loading loading-spinner loading-xs"></span>
                {{ installingRembg ? '正在安装依赖…' : '一键安装' }}
              </button>
              <p v-if="installingRembg" class="text-[10px] text-base-content/50 mt-1.5 leading-relaxed">
                会先建独立虚拟环境再下载依赖（约 650MB），可能需要几分钟，请保持网络畅通。
              </p>
              <p v-if="rembgInstallResult" class="text-[10px] text-success/80 mt-1.5 leading-relaxed whitespace-pre-line break-all max-h-32 overflow-y-auto">{{ rembgInstallResult }}</p>
            </div>

            <div v-if="cutoutDone" class="bg-success/10 border border-success/25 rounded-lg p-2.5">
              <p class="text-[10px] text-base-content/70">已抠出主体，背景已透明。可切到「换背景」继续处理。</p>
            </div>

            <div>
              <label class="block text-[10px] font-medium text-base-content/60 mb-1">
                模型
                <span v-if="currentModelSize" class="text-base-content/40">（首次使用需下载 {{ currentModelSize }}）</span>
              </label>
              <select v-model="bgModel" class="select select-xs select-bordered w-full bg-picker-select">
                <option v-for="m in BG_MODELS" :key="m.value" :value="m.value">
                  {{ m.label }} — {{ m.size }}
                </option>
              </select>
              <p class="text-[10px] text-base-content/40 mt-1 leading-relaxed">
                模型越大效果越好但首次下载越久；只想快速试一下可选 u2netp。
              </p>
            </div>

            <label class="flex items-start gap-2 cursor-pointer">
              <input v-model="bgAlphaMatting" type="checkbox" class="checkbox checkbox-xs checkbox-primary mt-0.5" />
              <span class="text-[10px] leading-relaxed">
                <span class="font-medium">精细边缘</span>
                <span class="text-base-content/50 block">发丝、半透明物体边缘更自然，但明显更慢</span>
              </span>
            </label>
            </template>
          </template>
        </div>

        <!-- ============ 裁剪 ============ -->
        <div v-else-if="activeTool === 'crop'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <CropPanel
            v-else
            :crop="editor.state.value.crop"
            :canvas-w="editor.transformedSize.value.w"
            :canvas-h="editor.transformedSize.value.h"
            @config="onCropCommit"
          />
        </div>

        <!-- ============ 图片压缩 ============ -->
        <div v-else-if="activeTool === 'compress'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <CompressPanel
            v-else
            :cfg="compressCfg"
            :result="compressResult"
            :running="compressRunning"
            :is-desktop="isTauri()"
            @config="onCompressConfig"
            @run="runCompress"
            @save="saveCompressResult"
          />
        </div>

        <!-- ============ 导出设置 ============ -->
        <div v-else-if="activeTool === 'export'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <ExportPanel
            v-else
            :cfg="exportCfg"
            :base-w="editor.outputSize.value.w"
            :base-h="editor.outputSize.value.h"
            @config="onExportCommit"
            @live="onExportLive"
          />
        </div>

        <!-- ============ 图片拼接 ============ -->
        <div v-else-if="activeTool === 'collage'">
          <CollagePanel
            :items="collage.items.value"
            :cfg="collage.config.value"
            :count-hint="collage.countHint.value"
            :canvas-w="collage.canvasSize.value.w"
            :canvas-h="collage.canvasSize.value.h"
            @add="pickCollageImages"
            @remove="onCollageRemove"
            @move="onCollageMove"
            @clear="collage.clear"
            @layout="onCollageLayout"
            @config="onCollageConfig"
            @live="onCollageLive"
          />
        </div>

        <!-- ============ 美颜（磨皮 / 液化）============ -->
        <div v-else-if="activeTool === 'beauty'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <BeautyPanel
            v-else
            :smooth="editor.state.value.smooth"
            :params="liquifyParams"
            :kind="liquifyKind"
            :ops="editor.state.value.liquify"
            :tab="beautyTab"
            @smooth="onSmoothCommit"
            @smooth-live="onSmoothLive"
            @kind="onLiquifyKind"
            @params="onLiquifyParams"
            @params-live="onLiquifyParamsLive"
            @remove-op="onLiquifyRemove"
            @clear-ops="onLiquifyClear"
            @tab="beautyTab = $event"
          />
        </div>

        <!-- ============ 涂抹（画笔/马赛克/模糊/局部调整）============ -->
        <div v-else-if="activeTool === 'paint'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <PaintPanel
            v-else
            :active-kind="paintKind"
            :params="paintParams"
            :strokes="editor.state.value.strokes"
            :region="paintRegion"
            @kind="onPaintKind"
            @remove="onStrokeRemove"
            @clear-all="onStrokesClear"
            @patch="onPaintPatch"
            @live="onPaintLive"
          />
        </div>

        <!-- ============ 文字 / 贴纸（元素图层） ============ -->
        <div v-else-if="activeTool === 'layers'">
          <div v-if="!hasImage" class="text-[10px] text-base-content/40 py-2">请先选择一张图片。</div>
          <LayersPanel
            v-else
            ref="layersPanelRef"
            :elements="editor.state.value.elements"
            :selected-id="selectedElementId"
            @select="selectedElementId = $event"
            @add-text="addTextElement"
            @add-sticker="addStickerElement"
            @remove="onElementRemove"
            @move="onElementMove"
            @clear-all="onClearElements"
            @patch="onElementPatch"
            @live="onElementLive"
          />
        </div>
      </div>

      <!-- Execute / Actions -->
      <div class="px-3 pb-3 pt-2 border-t border-base-300 shrink-0 space-y-1.5">
        <!-- 处理中进度 -->
        <div v-if="processing" class="bg-base-200 rounded-lg px-2.5 py-2">
          <div class="flex items-center gap-1.5 text-[10px] text-base-content/70">
            <span class="loading loading-spinner loading-xs"></span>
            <span class="font-medium">{{ progressPhase ? phaseLabel(progressPhase) : '处理中…' }}</span>
          </div>
          <p v-if="progressMessage" class="text-[10px] text-base-content/40 mt-0.5 truncate" :title="progressMessage">{{ progressMessage }}</p>
          <!-- 下载进度条：Rust 侧同一阶段内容变化时也会持续推送（2026-10-11 改） -->
          <div v-if="progressPhase === 'downloading' || progressPhase === 'downloading-model'" class="mt-1.5">
            <progress
              class="progress progress-info w-full h-1.5"
              :value="downloadPct"
              max="100"
            ></progress>
            <p class="text-[10px] text-base-content/45 mt-1 leading-relaxed">
              <span v-if="downloadPct > 0">{{ downloadPct }}% · </span>
              下载期间请保持网络畅通。仅需一次，之后会缓存复用。
            </p>
          </div>
        </div>

        <!-- 拼图：导出由通用导出按钮处理，这里只提示状态 -->
        <p
          v-if="activeTool === 'collage' && collage.count.value > 0 && !collage.countSatisfied.value"
          class="text-[10px] text-warning/90 leading-relaxed"
        >
          {{ collage.countHint.value }}
        </p>

        <!-- 抠图：主按钮 -->
        <button
          v-if="activeTool === 'cutout' && hasImage && !processing"
          class="btn btn-primary btn-sm w-full gap-1.5 text-[11px]"
          :disabled="rembgAvailable === false"
          @click="runCutout"
        >
          <SvgIcon name="sparkles" size="12" />
          {{ cutoutDone ? '重新抠图' : '一键抠图' }}
        </button>
        <button
          v-else-if="processing"
          class="btn btn-error btn-sm w-full gap-1.5 text-[11px]"
          @click="cancelRemoveBg"
        >
          <SvgIcon name="x" size="12" />
          取消
        </button>

        <!-- 压缩：主按钮（依赖桌面端 Rust 压缩引擎） -->
        <button
          v-if="activeTool === 'compress' && hasImage && !compressRunning"
          class="btn btn-primary btn-sm w-full gap-1.5 text-[11px]"
          :disabled="!isTauri()"
          @click="runCompress"
        >
          <SvgIcon name="compress" size="12" />
          开始压缩
        </button>
        <button
          v-else-if="activeTool === 'compress' && compressRunning"
          class="btn btn-error btn-sm w-full gap-1.5 text-[11px]"
          disabled
        >
          <span class="loading loading-spinner loading-xs"></span>
          正在压缩…
        </button>

        <!-- 历史 -->
        <div class="flex items-center gap-1.5">
          <button
            class="btn btn-ghost btn-xs flex-1 gap-1 text-[10px]"
            :disabled="!editor.canUndo.value"
            title="撤销 (Ctrl+Z)"
            @click="editor.undo"
          >
            <SvgIcon name="undo" size="10" />
            撤销
          </button>
          <button
            class="btn btn-ghost btn-xs flex-1 gap-1 text-[10px]"
            :disabled="!editor.canRedo.value"
            title="重做 (Ctrl+Shift+Z)"
            @click="editor.redo"
          >
            <SvgIcon name="redo" size="10" />
            重做
          </button>
        </div>

        <!-- 导出 -->
        <button
          class="btn btn-primary btn-sm w-full gap-1.5 text-[11px]"
          :disabled="activeTool === 'collage' ? !collage.hasImages.value : !hasImage"
          @click="exportImage"
        >
          <SvgIcon name="download" size="12" />
          导出图片
        </button>

        <p v-if="errorMsg" class="text-[10px] text-error flex items-start gap-1 whitespace-pre-line">
          <SvgIcon name="alertTriangle" size="10" class="mt-0.5 shrink-0" />
          <span>{{ errorMsg }}</span>
        </p>
      </div>
    </aside>

    <!-- Right Panel: Canvas -->
    <main class="flex-1 flex flex-col overflow-hidden bg-base-200 min-w-0">
      <!-- Header -->
      <div class="flex items-center justify-between px-4 py-2 bg-base-100 border-b border-base-300 shrink-0">
        <div class="flex items-center gap-2">
          <SvgIcon name="eye" size="12" class="text-base-content/50" />
          <span class="text-[11px] font-medium text-base-content/70">编辑预览</span>
        </div>
        <div class="flex items-center gap-1.5">
          <button class="btn btn-ghost btn-xs text-[10px] gap-1" title="恢复初始状态" :disabled="!hasImage" @click="editor.reset">
            <SvgIcon name="refresh" size="12" />
            重置
          </button>
        </div>
      </div>

      <!-- Canvas -->
      <ImageEditorCanvas
        :canvas="editorCanvas"
        :has-image="hasImage"
        :preview-w="editor.previewDim.value.w"
        :preview-h="editor.previewDim.value.h"
        :output-w="editor.outputSize.value.w"
        :output-h="editor.outputSize.value.h"
        @ready="onCanvasReady"
      >
        <template #overlay="{ displayW, displayH }">
          <!--
            裁剪叠加层与元素叠加层互斥：裁剪时元素不可编辑。
            两者若同时存在，裁剪框的遮罩会盖住元素手柄，且「拖框」与「拖元素」
            的手势会互相抢事件。
          -->
          <template v-if="activeTool === 'crop' && editor.state.value.crop.enabled && displayW > 0">
            <CropOverlay
              :crop="editor.state.value.crop"
              :display-w="displayW"
              :display-h="displayH"
              :canvas-w="editor.transformedSize.value.w"
              :canvas-h="editor.transformedSize.value.h"
              @live="onCropLive"
              @commit="onCropCommit"
            />
          </template>
          <OverlayLayer
            v-else-if="activeTool === 'layers' && displayW > 0"
            :elements="editor.state.value.elements"
            :selected-id="selectedElementId"
            :display-w="displayW"
            :display-h="displayH"
            :measure="measureText"
            @select="selectedElementId = $event"
            @live="onElementLive"
            @commit="onElementPatch"
          />
          <PaintOverlay
            v-else-if="activeTool === 'paint' && displayW > 0"
            :mode="paintKind"
            :brush-size="paintParams.size"
            :display-w="displayW"
            :display-h="displayH"
            :region="paintRegion"
            :current-points="activeStrokePoints"
            @begin="onStrokeBegin"
            @points="onStrokePoints"
            @end="onStrokeEnd"
            @region="onPaintRegionCommit"
            @region-live="onPaintRegionLive"
          />
          <LiquifyOverlay
            v-else-if="activeTool === 'beauty' && displayW > 0"
            :kind="liquifyKind"
            :radius="liquifyParams.radius"
            :display-w="displayW"
            :display-h="displayH"
            @begin="onLiquifyBegin"
            @move="onLiquifyMove"
            @end="onLiquifyEnd"
          />
          <!-- 智能消除：涂抹蒙版（仅消除模式需要涂；扩图模式无需交互） -->
          <EraseOverlay
            v-else-if="activeTool === 'erase' && eraseMode === 'erase' && displayW > 0"
            ref="eraseOverlayRef"
            :brush-size="eraseBrushSize"
            :display-w="displayW"
            :display-h="displayH"
            :clear-token="eraseClearToken"
            @change="eraseHasMask = $event"
          />
          <!-- 涂抹抠图：SAM 点选 -->
          <SamOverlay
            v-else-if="activeTool === 'cutout' && cutoutMode === 'sam' && displayW > 0"
            :points="samPoints"
            :display-w="displayW"
            :display-h="displayH"
            @add="onSamAddPoint"
          />
        </template>
      </ImageEditorCanvas>

      <!-- Status Bar -->
      <div
        v-if="hasImage"
        class="flex items-center gap-3 px-4 py-1.5 bg-base-100 border-t border-base-300 shrink-0 text-[10px] text-base-content/50"
      >
        <span class="flex items-center gap-1">
          <SvgIcon name="maximize" size="9" />
          输出 {{ editor.outputSize.value.w }}×{{ editor.outputSize.value.h }}
        </span>
        <span v-if="sourceSizeLabel" class="flex items-center gap-1">
          <SvgIcon name="file" size="9" />
          原图 {{ sourceSizeLabel }}
        </span>
        <span v-if="editor.state.value.transform.rotate !== 0" class="text-primary">
          旋转 {{ editor.state.value.transform.rotate }}°
        </span>
        <span v-if="bgLabel" class="text-primary">{{ bgLabel }}</span>
      </div>
    </main>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'ImageProcessor' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import BackgroundPanel from '@/components/image/BackgroundPanel.vue'
import GeometryPanel from '@/components/image/GeometryPanel.vue'
import FilterPanel from '@/components/image/FilterPanel.vue'
import CollagePanel from '@/components/image/CollagePanel.vue'
import WatermarkPanel from '@/components/image/WatermarkPanel.vue'
import CropPanel from '@/components/image/CropPanel.vue'
import ExportPanel from '@/components/image/ExportPanel.vue'
import CompressPanel from '@/components/image/CompressPanel.vue'
import CropOverlay from '@/components/image/CropOverlay.vue'
import OverlayLayer from '@/components/image/OverlayLayer.vue'
import LayersPanel from '@/components/image/LayersPanel.vue'
import PaintOverlay from '@/components/image/PaintOverlay.vue'
import PaintPanel from '@/components/image/PaintPanel.vue'
import BeautyPanel from '@/components/image/BeautyPanel.vue'
import LiquifyOverlay from '@/components/image/LiquifyOverlay.vue'
import ErasePanel, { type EraseMode } from '@/components/image/ErasePanel.vue'
import FaceSwapPanel from '@/components/image/FaceSwapPanel.vue'
import EraseOverlay from '@/components/image/EraseOverlay.vue'
import SamOverlay, { type SamPoint } from '@/components/image/SamOverlay.vue'
import ImageEditorCanvas from '@/components/image/ImageEditorCanvas.vue'
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { parseDownloadPercent } from '@/utils/downloadProgress'
import { tauriCall } from '@/utils/tauri-api'
import { getTauriAPI, isTauri } from '@/utils/tauri-api'
import type { ImageCompressResult } from '@/utils/tauri-api'
import { useImageEditor } from '@/composables/useImageEditor'
import { useCollage } from '@/composables/useCollage'
import type {
  BackgroundConfig,
  CollageConfig,
  CollageLayout,
  FilterConfig,
  ImageTransform,
  WatermarkConfig,
  CropConfig,
  CropRect,
  ExportConfig,
  ImageCompressConfig,
  OverlayElement,
  Stroke,
  StrokeKind,
  StrokePoint,
  Rect,
  SmoothConfig,
  LiquifyOp,
  LiquifyKind,
} from '@/utils/imageOps'
import {
  DEFAULT_EXPORT,
  DEFAULT_COMPRESS,
  DEFAULT_OVERLAY,
  DEFAULT_STROKE,
  DEFAULT_LIQUIFY,
  formatToExt,
} from '@/utils/imageOps'

// ============ 编辑器实例 ============

const editorCanvas = ref<HTMLCanvasElement | null>(null)

const editor = useImageEditor({ canvas: editorCanvas })

// 拼图是**独立的合成模型**（多图排版 vs 单图编辑），故独立一套状态与画布。
// 两者共用同一个 canvas 元素（同一时刻只有一个工具在编辑它）。
const collageCanvas = ref<HTMLCanvasElement | null>(null)
const collage = useCollage({ canvas: collageCanvas })

function onCanvasReady(el: HTMLCanvasElement | null) {
  editorCanvas.value = el
  // 两个编辑器共用画布元素，都要拿到引用
  collageCanvas.value = el
  // 画布挂载/切换后必须重绘一次：否则首次载入图片时画布还是空白
  if (el) {
    redrawActive()
  }
}

/**
 * 重绘当前工具对应的画布。
 *
 * 编辑器与拼图各自持有渲染逻辑，切换工具时必须重绘 ——
 * 否则切到拼图会看到上一张单图编辑的画面残留。
 */
function redrawActive() {
  if (activeTool.value === 'collage') {
    collage.render()
  } else {
    editor.render()
  }
}

const hasImage = editor.hasImage

// ============ 工具 ============

type ToolId =
  | 'cutout'
  | 'faceswap'
  | 'erase'
  | 'background'
  | 'geometry'
  | 'filter'
  | 'beauty'
  | 'paint'
  | 'layers'
  | 'watermark'
  | 'crop'
  | 'collage'
  | 'compress'
  | 'export'

const TOOLS: { id: ToolId; label: string; icon: string; hint: string; needsImage: boolean }[] = [
  { id: 'cutout', label: '智能抠图', icon: 'sparkles', hint: 'AI 识别主体并移除背景', needsImage: true },
  { id: 'erase', label: '智能消除', icon: 'eraser', hint: '涂抹去掉物体，或向外扩图', needsImage: true },
  { id: 'faceswap', label: 'AI 换脸', icon: 'faceSwap', hint: '把一张脸换到画面中的人脸上', needsImage: true },
  { id: 'background', label: '换背景', icon: 'droplet', hint: '透明 / 纯色 / 渐变 / 图片', needsImage: true },
  { id: 'geometry', label: '旋转翻转', icon: 'rotateRight', hint: '旋转 90° 步进与镜像', needsImage: true },
  { id: 'filter', label: '滤镜', icon: 'sliders', hint: '亮度/对比度/饱和度/色温/锐化', needsImage: true },
  { id: 'beauty', label: '美颜', icon: 'smile', hint: '保边磨皮 + 液化瘦脸/大眼', needsImage: true },
  { id: 'paint', label: '涂抹', icon: 'pencil', hint: '画笔涂色、马赛克打码、局部调整', needsImage: true },
  { id: 'layers', label: '文字贴纸', icon: 'fileText', hint: '文字与贴纸图层，可拖动缩放旋转', needsImage: true },
  { id: 'watermark', label: '水印', icon: 'droplet', hint: '文字或图片水印，可平铺', needsImage: true },
  { id: 'crop', label: '裁剪', icon: 'crop', hint: '拖框裁剪，支持固定比例', needsImage: true },
  { id: 'collage', label: '图片拼接', icon: 'layers', hint: '多图排版成一张', needsImage: false },
  { id: 'compress', label: '图片压缩', icon: 'compress', hint: '多格式压缩，PNG 优化不增大', needsImage: true },
  { id: 'export', label: '导出设置', icon: 'download', hint: '格式/质量/输出尺寸', needsImage: true },
]

const activeTool = ref<ToolId>('cutout')

// ============ 文件选择 / 拖拽 ============

const dragOver = ref(false)
const sourceName = ref('')
const sourceSize = ref(0)

let unlistenDragDrop: (() => void) | undefined

onMounted(async () => {
  try {
    const { getCurrentWebviewWindow } = await import('@tauri-apps/api/webviewWindow')
    const win = getCurrentWebviewWindow()
    unlistenDragDrop = await win.onDragDropEvent(({ payload }) => {
      if (payload.type === 'drop' && payload.paths?.length > 0) {
        void loadFromPath(payload.paths[0])
      }
    })
  } catch { /* 非 Tauri 环境（浏览器调试） */ }

  // 抠图进度
  try {
    const { listen } = await import('@tauri-apps/api/event')
    unlistenRemoveBgProgress = await listen('remove-bg-progress', (e: any) => {
      progressPhase.value = e?.payload?.phase || ''
      progressMessage.value = e?.payload?.message || ''
    })
    // AI（消除 / 扩图 / SAM）进度。阶段文案直接透传给对应面板。
    unlistenAiProgress = await listen('ai-progress', (e: any) => {
      const phase = e?.payload?.phase || ''
      const msg = e?.payload?.message || ''
      if (eraseRunning.value) {
        eraseProgressMessage.value = aiPhaseLabel(phase, msg)
      }
    })
  } catch { /* 非 Tauri 环境 */ }

  // 键盘快捷键：撤销 / 重做
  window.addEventListener('keydown', onKeydown)

  checkRembg()
  refreshAiStatus()
})

onUnmounted(() => {
  unlistenDragDrop?.()
  unlistenRemoveBgProgress?.()
  unlistenAiProgress?.()
  window.removeEventListener('keydown', onKeydown)
  tauriCall('clean_temp_dir', { maxAgeHours: 24 }).catch(() => {})
})

/** AI 阶段 → 界面文案（未识别的阶段不编造，回退到"处理中"）。 */
function aiPhaseLabel(phase: string, fallback: string): string {
  switch (phase) {
    case 'downloading': return '正在下载模型…'
    case 'extracting': return '正在解压模型…'
    case 'model-ready': return '模型就绪'
    case 'encoding': return '正在分析图像…'
    case 'decoding': return '正在生成蒙版…'
    case 'inpainting': return '正在修复…'
    default: return fallback || '处理中…'
  }
}

function onKeydown(e: KeyboardEvent) {
  if (!(e.ctrlKey || e.metaKey)) { return }
  const k = e.key.toLowerCase()
  if (k === 'z' && !e.shiftKey) {
    e.preventDefault()
    editor.undo()
  } else if ((k === 'z' && e.shiftKey) || k === 'y') {
    e.preventDefault()
    editor.redo()
  }
}

async function selectFile() {
  // Web 端没有 Tauri dialog：用浏览器原生文件选择
  if (!isTauri()) {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = 'image/*'
    input.onchange = () => {
      const f = input.files?.[0]
      if (f) { void loadFromBlob(f, f.name, f.size) }
    }
    input.click()
    return
  }
  try {
    const { open } = await import('@tauri-apps/plugin-dialog')
    const selected = await open({
      multiple: false,
      filters: [{ name: '图片', extensions: ['jpg', 'jpeg', 'png', 'webp', 'gif', 'bmp'] }],
    })
    if (selected) {
      await loadFromPath(selected as string)
    }
  } catch (e: any) {
    errorMsg.value = '打开文件失败：' + (e?.message || String(e))
  }
}

function onDrop(event: DragEvent) {
  dragOver.value = false
  const files = event.dataTransfer?.files
  if (!files || files.length === 0) { return }
  const file = files[0]

  // 桌面端：Tauri 会给拖入的 File 附带真实路径，**任何文件类型都有**。
  // 因此这里**不能**用扩展名/MIME 拒绝 —— 把 photo.jpg 改名成 .txt 依然应该能打开，
  // 真正的判断应该交给解码器（解不开才是真的不是图片）。
  const path = (file as any).path as string | undefined
  if (path) {
    void loadFromPath(path)
    return
  }

  // Web 端：没有路径，只能靠浏览器给的 MIME 判断
  if (file.type.startsWith('image/')) {
    void loadFromBlob(file, file.name, file.size)
  } else {
    errorMsg.value = '请选择图片文件'
  }
}

/** 从本地路径载入（桌面端）。 */
async function loadFromPath(path: string) {
  errorMsg.value = ''
  try {
    const url = await resolveImageUrl(path)
    if (!url) {
      errorMsg.value = '无法读取该图片'
      return
    }
    await editor.loadImage(url)
    sourceName.value = path.replace(/\\/g, '/').split('/').pop() || ''
    try {
      const { stat } = await import('@tauri-apps/plugin-fs')
      sourceSize.value = Number((await stat(path)).size)
    } catch { /* 体积获取失败不影响编辑 */ }
    // 载入新图后清空抠图/压缩状态标记
    cutoutDone.value = false
    compressResult.value = null
    originalFilePath.value = path
    sourceUrl.value = url
  } catch (e: any) {
    errorMsg.value = '载入失败：' + (e?.message || String(e))
  }
}

/** 从浏览器 File 载入（Web 端）。 */
async function loadFromBlob(file: File, name: string, size: number) {
  errorMsg.value = ''
  try {
    await editor.loadImage(file)
    sourceName.value = name
    sourceSize.value = size
    cutoutDone.value = false
    compressResult.value = null
    originalFilePath.value = ''
    sourceUrl.value = ''
  } catch (e: any) {
    errorMsg.value = '载入失败：' + (e?.message || String(e))
  }
}

function clearFile() {
  sourceName.value = ''
  sourceSize.value = 0
  sourceUrl.value = ''
  originalFilePath.value = ''
  cutoutDone.value = false
  compressResult.value = null
  bgImageName.value = ''
  errorMsg.value = ''
  // 交给编辑器统一复位（含清空撤销栈与画布重绘）
  editor.clearImage()
}

// ============ 图片 URL 解析 ============

const sourceUrl = ref('')
const originalFilePath = ref('')

async function resolveImageUrl(path: string): Promise<string> {
  const { resolveImageUrl: fn } = await import('./imageUrl')
  return fn(path)
}

// ============ 抠图 ============

const cutoutDone = ref(false)
const processing = ref(false)
const errorMsg = ref('')
const progressPhase = ref('')
/** 下载百分比：解析不出时为 0（progress 退化为不确定态，不假装有进度）。 */
const downloadPct = computed(() => parseDownloadPercent(progressMessage.value))
const progressMessage = ref('')

let unlistenRemoveBgProgress: (() => void) | undefined

const bgModel = ref('bria-rmbg')
const bgAlphaMatting = ref(false)

const rembgAvailable = ref<boolean | null>(null)
const rembgHint = ref('')
const installingRembg = ref(false)
const rembgInstallResult = ref('')

const BG_MODELS = [
  { value: 'bria-rmbg', label: 'bria-rmbg（质量最好）', size: '约 1GB' },
  { value: 'u2net', label: 'u2net（均衡）', size: '约 176MB' },
  { value: 'u2netp', label: 'u2netp（最快，体积最小）', size: '约 5MB' },
  { value: 'isnet-general-use', label: 'isnet（通用场景）', size: '约 176MB' },
  { value: 'u2net_human_seg', label: 'u2net（人像专用）', size: '约 176MB' },
  { value: 'isnet-anime', label: 'isnet（动漫专用）', size: '约 176MB' },
]

const currentModelSize = computed(() => BG_MODELS.find((m) => m.value === bgModel.value)?.size ?? '')

function phaseLabel(phase: string): string {
  switch (phase) {
    case 'starting': return '正在启动…'
    case 'downloading': return '正在下载 AI 模型'
    // 兼容旧名（Rust 的 parse_phase 白名单里实际是 downloading）
    case 'downloading-model': return '正在下载 AI 模型'
    case 'extracting': return '正在解压模型'
    case 'model-ready': return '模型已就绪'
    case 'loading-model': return '正在加载模型'
    case 'error': return '出错了'
    case 'done': return '完成'
    default: return '处理中…'
  }
}

async function checkRembg() {
  try {
    const st = await getTauriAPI().rembgStatus()
    rembgAvailable.value = st.available
    rembgHint.value = st.hint || ''
  } catch {
    rembgAvailable.value = null
  }
}

async function installRembg() {
  if (installingRembg.value) { return }
  // ★ 与同文件 `runCutout` 一致的守卫：桌面专属能力在浏览器里
  //   必须给出**可理解的说明**，而不是让后端错误原文
  //   （`Web 端暂未实现命令: rembg_install`）显示在提示条上。
  //   这里会**在本机下载 AI 模型 / 装 Python 依赖**，
  //   本质上只能在运行桌面客户端的那台机器上做。
  if (!isTauri()) {
    errorMsg.value = '安装抠图依赖需要桌面端支持（会在本机下载 AI 模型）'
    return
  }
  installingRembg.value = true
  errorMsg.value = ''
  rembgInstallResult.value = ''
  try {
    const detail = await getTauriAPI().rembgInstall()
    rembgInstallResult.value = detail || ''
    await checkRembg()
    if (rembgAvailable.value === false && detail) {
      errorMsg.value = '依赖已下载但未通过校验，详情见上方提示。'
    }
  } catch (e: any) {
    errorMsg.value = e?.message || String(e)
  } finally {
    installingRembg.value = false
  }
}

async function cancelRemoveBg() {
  // 取消的是**桌面端进程内**正在跑的抠图任务（依赖 Tauri 侧任务表），
  // 浏览器里没有这个上下文。守卫同 `runCutout`。
  if (!isTauri()) {
    errorMsg.value = '取消抠图需要桌面端支持'
    return
  }
  await getTauriAPI().removeBgCancel()
}

/**
 * 执行抠图：调后端 → 得到透明背景的 PNG → 作为**新主体**载入编辑器。
 *
 * # 为什么要重新载入而不是叠加一层
 *
 * 抠图结果是"同样的画面但背景透明"，它与原图**像素级对齐**。载入为新主体后，
 * 后续所有编辑（换背景、旋转）都以它为准，模型保持单一，无需图层合成。
 * 代价是原图被替换 —— 但用户要的就是这个（抠完当然用抠图结果继续）。
 */
async function runCutout() {
  if (!hasImage.value || processing.value) { return }
  if (!isTauri()) {
    errorMsg.value = '智能抠图需要桌面端支持（依赖本地 AI 模型）'
    return
  }
  if (!originalFilePath.value) {
    errorMsg.value = '抠图需要本地文件路径，请通过文件选择器重新选择图片'
    return
  }

  processing.value = true
  errorMsg.value = ''
  progressPhase.value = ''
  progressMessage.value = ''

  try {
    const outPath = await getTauriAPI().imageRemoveBg(originalFilePath.value, {
      model: bgModel.value || undefined,
      alphaMatting: bgAlphaMatting.value || undefined,
      // 抠图只输出主体（背景透明），背景替换交给编辑器处理 ——
      // 这样"换背景"可以反复调整而不必重跑模型
      bgColor: undefined,
      bgImage: undefined,
    })

    const url = await resolveImageUrl(outPath)
    if (!url) {
      throw new Error('无法读取抠图结果')
    }
    await editor.loadImage(url)
    // 抠图结果路径作为新的"原始文件"，便于再次抠图
    originalFilePath.value = outPath
    sourceUrl.value = url
    sourceName.value = sourceName.value.replace(/\.\w+$/, '') + '_cutout.png'
    cutoutDone.value = true
  } catch (e: any) {
    errorMsg.value = e?.message || String(e) || '抠图失败'
  } finally {
    processing.value = false
  }
}

// ============ 换背景 ============

const bgImageName = ref('')

function onBgCommit(mutate: (s: { background: BackgroundConfig }) => void) {
  editor.commit((s) => mutate(s as { background: BackgroundConfig }))
}

function onBgLive(mutate: (s: { background: BackgroundConfig }) => void) {
  editor.setLive((s) => mutate(s as { background: BackgroundConfig }))
}

async function pickBackgroundImage() {
  // 桌面端：文件对话框（拿到 URL 字符串）；Web 端：input[type=file]（拿到 File）
  // 两者都是 decodeToAsset 接受的输入类型
  let file: string | File | null = null
  let name = ''

  if (isTauri()) {
    try {
      const { open } = await import('@tauri-apps/plugin-dialog')
      const selected = await open({
        multiple: false,
        filters: [{ name: '图片', extensions: ['jpg', 'jpeg', 'png', 'webp', 'bmp'] }],
      })
      if (!selected) { return }
      const path = selected as string
      const url = await resolveImageUrl(path)
      if (!url) { return }
      file = url
      name = path.replace(/\\/g, '/').split('/').pop() || ''
    } catch (e: any) {
      errorMsg.value = '选择背景图失败：' + (e?.message || String(e))
      return
    }
  } else {
    const picked = await new Promise<File | null>((resolve) => {
      const input = document.createElement('input')
      input.type = 'file'
      input.accept = 'image/*'
      input.onchange = () => resolve(input.files?.[0] ?? null)
      input.click()
    })
    if (!picked) { return }
    file = picked
    name = picked.name
  }

  if (!file) { return }
  try {
    const assetId = await editor.loadBackgroundImage(file)
    bgImageName.value = name
    editor.commit((s) => {
      s.background.kind = 'image'
      s.background.imageAssetId = assetId
    })
  } catch (e: any) {
    errorMsg.value = '背景图载入失败：' + (e?.message || String(e))
  }
}

// ============ 工具切换 ============

/**
 * 切换工具。
 *
 * ⚠️ 必须重绘：编辑器与拼图共用同一个 canvas 元素，不重绘会把上一个工具
 * 的画面留在屏幕上（切到拼图却看到单图编辑的结果）。用 nextTick 等面板
 * 渲染完再画，避免画到尺寸还没更新的画布上。
 */
function switchTool(id: ToolId) {
  activeTool.value = id
  nextTick(() => redrawActive())
}

// ============ 图片拼接 ============

/** 选择多张图片加入拼图。 */
async function pickCollageImages() {
  if (isTauri()) {
    try {
      const { open } = await import('@tauri-apps/plugin-dialog')
      const selected = await open({
        multiple: true,
        filters: [{ name: '图片', extensions: ['jpg', 'jpeg', 'png', 'webp', 'bmp'] }],
      })
      if (!selected) { return }
      const paths = Array.isArray(selected) ? selected : [selected]
      const urls: string[] = []
      for (const p of paths) {
        const u = await resolveImageUrl(p as string)
        if (u) { urls.push(u) }
      }
      await collage.addImages(urls)
    } catch (e: any) {
      errorMsg.value = '选择图片失败：' + (e?.message || String(e))
    }
    return
  }

  // Web 端：原生多选
  const files = await new Promise<File[]>((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = 'image/*'
    input.multiple = true
    input.onchange = () => resolve([...(input.files ?? [])])
    input.click()
  })
  if (files.length) {
    await collage.addImages(files)
  }
}

function onCollageRemove(id: string) {
  collage.removeImage(id)
}

function onCollageMove(id: string, dir: -1 | 1) {
  collage.moveImage(id, dir)
}

function onCollageLayout(layout: CollageLayout) {
  collage.setLayout(layout)
}

function onCollageConfig(patch: Partial<CollageConfig>) {
  collage.setConfig(patch)
}

/**
 * 拼图的实时预览。
 *
 * 拼图没有撤销栈（它的"历史"是图片列表本身，用增删来管理更直观），
 * 所以 live 与 config 目前等价 —— 保留两个事件是为了将来接撤销栈时
 * 不必改调用方。
 */
function onCollageLive(patch: Partial<CollageConfig>) {
  collage.setConfig(patch)
}

// ============ 裁剪 ============

/**
 * 裁剪变更（写历史）。
 *
 * `CropPanel` 传的是 patch，`CropOverlay` 传的是完整的 rect ——
 * 两者在这里归一化。
 */
function onCropCommit(patch: Partial<CropConfig> | CropRect) {
  const isRect = 'x' in patch && 'y' in patch && 'w' in patch && 'h' in patch
  editor.commit((s) => {
    if (isRect) {
      s.crop.rect = { ...(patch as CropRect) }
    } else {
      s.crop = { ...s.crop, ...(patch as Partial<CropConfig>) }
    }
  })
}

/** 拖动中的实时预览（不写历史）。 */
function onCropLive(rect: CropRect) {
  editor.setLive((s) => {
    s.crop.rect = { ...rect }
  })
}

// ============ 图片压缩 ============

const compressCfg = ref<ImageCompressConfig>({ ...DEFAULT_COMPRESS })
const compressResult = ref<ImageCompressResult | null>(null)
const compressRunning = ref(false)

function onCompressConfig(patch: Partial<ImageCompressConfig>) {
  compressCfg.value = { ...compressCfg.value, ...patch }
  // 参数变了，旧结果失效
  compressResult.value = null
}

/** 压缩原始文件（不是画布导出），依赖本机的多格式压缩引擎。 */
async function runCompress() {
  if (!isTauri()) {
    errorMsg.value = '图片压缩需要桌面端支持（依赖本机图像优化引擎），请在 SuperTool 桌面客户端中使用。'
    return
  }
  if (!originalFilePath.value) {
    errorMsg.value = '当前图片缺少本地路径，请重新选择文件后再压缩。'
    return
  }
  errorMsg.value = ''
  compressResult.value = null
  compressRunning.value = true
  try {
    const cfg = compressCfg.value
    const result = await getTauriAPI().imageCompressWithOptions(originalFilePath.value, {
      quality: cfg.quality,
      targetFormat: cfg.targetFormat || null,
      maxWidth: cfg.maxWidth,
      maxHeight: cfg.maxHeight,
      lossless: cfg.lossless,
    })
    compressResult.value = result
  } catch (e: any) {
    errorMsg.value = '压缩失败：' + (e?.message || String(e))
  } finally {
    compressRunning.value = false
  }
}

/** 把压缩结果另存到用户指定位置。 */
async function saveCompressResult() {
  const res = compressResult.value
  if (!res || !isTauri()) { return }
  errorMsg.value = ''
  try {
    const { save } = await import('@tauri-apps/plugin-dialog')
    const { readFile, writeFile } = await import('@tauri-apps/plugin-fs')
    const base = (sourceName.value || 'image').replace(/\.\w+$/, '')
    const dest = await save({
      defaultPath: `${base}_compressed.${res.format === 'jpeg' ? 'jpg' : res.format}`,
      filters: [{ name: '图片', extensions: [res.format === 'jpeg' ? 'jpg' : res.format] }],
    })
    if (!dest) { return }
    const bytes = await readFile(res.outputPath)
    await writeFile(dest as string, bytes)
  } catch (e: any) {
    errorMsg.value = '保存压缩结果失败：' + (e?.message || String(e))
  }
}

// ============ 导出设置 ============

const exportCfg = ref<ExportConfig>({ ...DEFAULT_EXPORT })

function onExportCommit(patch: Partial<ExportConfig>) {
  exportCfg.value = { ...exportCfg.value, ...patch }
}

function onExportLive(patch: Partial<ExportConfig>) {
  exportCfg.value = { ...exportCfg.value, ...patch }
}

// ============ 水印 ============

const watermarkImageName = ref('')

function onWatermarkCommit(mutate: (s: { watermark: WatermarkConfig }) => void) {
  editor.commit((s) => mutate(s as { watermark: WatermarkConfig }))
}

function onWatermarkLive(mutate: (s: { watermark: WatermarkConfig }) => void) {
  editor.setLive((s) => mutate(s as { watermark: WatermarkConfig }))
}

/** 选水印图（与背景图同样的取图流程）。 */
async function pickWatermarkImage() {
  let input: string | File | null = null
  let name = ''

  if (isTauri()) {
    try {
      const { open } = await import('@tauri-apps/plugin-dialog')
      const selected = await open({
        multiple: false,
        filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'webp', 'svg'] }],
      })
      if (!selected) { return }
      const url = await resolveImageUrl(selected as string)
      if (!url) { return }
      input = url
      name = (selected as string).replace(/\\/g, '/').split('/').pop() || ''
    } catch (e: any) {
      errorMsg.value = '选择水印图失败：' + (e?.message || String(e))
      return
    }
  } else {
    const f = await new Promise<File | null>((resolve) => {
      const el = document.createElement('input')
      el.type = 'file'
      el.accept = 'image/*'
      el.onchange = () => resolve(el.files?.[0] ?? null)
      el.click()
    })
    if (!f) { return }
    input = f
    name = f.name
  }

  if (!input) { return }
  try {
    const assetId = await editor.loadWatermarkImage(input)
    watermarkImageName.value = name
    editor.commit((s) => {
      s.watermark.kind = 'image'
      s.watermark.enabled = true
      s.watermark.imageAssetId = assetId
    })
  } catch (e: any) {
    errorMsg.value = '水印图载入失败：' + (e?.message || String(e))
  }
}

// ============ 几何 ============

function onGeomCommit(mutate: (s: { transform: ImageTransform }) => void) {
  editor.commit((s) => mutate(s as { transform: ImageTransform }))
}

// ============ 滤镜 ============

function onFilterCommit(mutate: (s: { filters: FilterConfig }) => void) {
  editor.commit((s) => mutate(s as { filters: FilterConfig }))
}

function onFilterLive(mutate: (s: { filters: FilterConfig }) => void) {
  editor.setLive((s) => mutate(s as { filters: FilterConfig }))
}

// ============ 导出 ============

async function exportImage() {
  // 按当前工具分流出图：拼图与单图编辑是两套合成模型
  const isCollage = activeTool.value === 'collage'
  if (isCollage ? !collage.hasImages.value : !hasImage.value) { return }
  errorMsg.value = ''
  try {
    const blob = isCollage
      ? await collage.exportBlob('image/png')
      : await editor.exportBlob(exportCfg.value)
    const base = isCollage
      ? 'collage'
      : (sourceName.value || 'image').replace(/\.\w+$/, '')
    // 扩展名必须跟随实际格式：选了 JPEG 却存成 .png 会让下游误判
    const ext = isCollage ? 'png' : formatToExt(exportCfg.value.format)
    const fileName = `${base}_edited.${ext}`

    if (!isTauri()) {
      const url = URL.createObjectURL(blob)
      const a = document.createElement('a')
      a.href = url
      a.download = fileName
      document.body.appendChild(a)
      a.click()
      document.body.removeChild(a)
      URL.revokeObjectURL(url)
      return
    }

    const { save } = await import('@tauri-apps/plugin-dialog')
    const { writeFile } = await import('@tauri-apps/plugin-fs')
    const dest = await save({
      defaultPath: fileName,
      filters: [{ name: 'PNG 图片', extensions: ['png'] }],
    })
    if (!dest) { return }
    const buf = new Uint8Array(await blob.arrayBuffer())
    await writeFile(dest as string, buf)
  } catch (e: any) {
    errorMsg.value = '导出失败：' + (e?.message || String(e))
  }
}

// ============ 元素图层（文字 / 贴纸）============

/** 当前选中的元素 id（可拖拽/改属性）。null = 未选中。 */
const selectedElementId = ref<string | null>(null)

/** 图层 id 序号（用于默认命名）。 */
let layerNameSeq = 0

const layersPanelRef = ref<InstanceType<typeof LayersPanel> | null>(null)

/**
 * 在画布可见区域内放置新元素。
 *
 * 尺寸用 `outputSize`（**裁剪后**的画面）而不是 `transformedSize`：
 * 元素最终显示在裁剪结果里，用未裁剪尺寸算会让元素在裁剪后偏到画面外。
 */
const editorCanvasSize = computed(() => editor.outputSize.value)

/** 新增文字。 */
function addTextElement() {
  const seq = ++layerNameSeq
  const id = editor.addElement({
    ...DEFAULT_OVERLAY,
    kind: 'text',
    text: seq === 1 ? '点击输入文字' : `文字 ${seq}`,
  })
  selectedElementId.value = id
}

/** 新增贴纸（用当前分组的首个 emoji）。 */
function addStickerElement() {
  const emoji = layersPanelRef.value?.pickSticker() ?? '😀'
  const id = editor.addElement({
    ...DEFAULT_OVERLAY,
    kind: 'sticker',
    emoji,
    // 贴纸默认比文字小一圈，且落在画面中心；emoji 是主体点缀而非标题
    width: 0.18,
    x: 0.5,
    y: 0.5,
    stroke: false,
  })
  selectedElementId.value = id
}

function onElementRemove(id: string) {
  editor.removeElement(id)
  if (selectedElementId.value === id) {
    selectedElementId.value = null
  }
}

function onElementMove(id: string, dir: -1 | 1) {
  editor.moveElement(id, dir)
}

function onClearElements() {
  editor.commit((s) => {
    s.elements = []
  })
  selectedElementId.value = null
}

/** 属性面板提交（写历史）。 */
function onElementPatch(id: string, patch: Partial<OverlayElement>) {
  editor.updateElement(id, patch)
}

/** 拖动中的实时预览（不写历史）。 */
function onElementLive(id: string, patch: Partial<OverlayElement>) {
  editor.setLive((s) => {
    s.elements = s.elements.map((e) => (e.id === id ? { ...e, ...patch } : e))
  })
}

/**
 * 测量回调：交给编辑器统一实现。
 *
 * 不能在这里用 `document.createElement('canvas')` 现算 —— 那样每次重渲染
 * 都要新建画布测量，且与导出时的度量可能不一致（导出用另一张离屏画布）。
 * 编辑器内部的 `measureText` 复用了同一份逻辑，保证预览与导出尺寸一致。
 */
const measureText = editor.measureText

// ============ 涂抹（画笔/马赛克/模糊/局部调整）============

/** 当前涂抹工具类型。 */
const paintKind = ref<StrokeKind>('brush')

/**
 * 当前参数。
 *
 * 与「已有笔迹」分开：用户在面板上调的参数要先能**预览笔刷大小**
 * （还没落笔就看不到笔迹），所以需要一份"待用参数"。
 * 使用同一 `patch` 通道修改，避免两套状态不一致。
 */
const paintParams = ref<Omit<Stroke, 'id' | 'kind'>>({
  ...DEFAULT_STROKE,
  points: [],
  region: { ...DEFAULT_STROKE.region },
  regionFilters: { ...DEFAULT_STROKE.regionFilters },
  regionHsl: { ...DEFAULT_STROKE.regionHsl },
})

/** 区域框（比例坐标）。区域笔迹创建后从笔迹反读，未创建前用这份。 */
const paintRegion = ref<Rect>({ ...DEFAULT_STROKE.region })

/**
 * 正在涂抹的笔迹的点。
 *
 * 不用 `paintParams.points`：那份是"待用参数"，涂抹中的点属于**笔迹状态**。
 * 混在一起会让"涂抹中改参数"意外清掉已画的点。
 */
const activeStrokePoints = ref<StrokePoint[]>([])

/** 当前生效的区域笔迹（若已有）。 */
const activeRegionStroke = computed(
  () => editor.state.value.strokes.filter((s) => s.kind === 'region').slice(-1)[0] ?? null,
)

/**
 * 切换涂抹工具。
 *
 * 区域笔迹是**单例**（画面同时只能有一个调整区域，多个区域框会互相遮挡且
 * 难以分辨）：切到其他工具时保留，再切回来继续用同一条；
 * 而画笔/马赛克是累积的（可以补涂），不复用。
 */
function onPaintKind(kind: StrokeKind) {
  paintKind.value = kind
  if (kind === 'region') {
    // 已有区域笔迹 → 用它的框与参数；否则用当前参数
    const s = activeRegionStroke.value
    if (s) {
      paintRegion.value = { ...s.region }
      paintParams.value = {
        ...paintParams.value,
        region: { ...s.region },
        regionFilters: { ...s.regionFilters },
        regionHsl: { ...s.regionHsl },
      }
    }
  }
}

/** 正在涂抹的笔迹（拖动期间临时存在于状态里，松手时"转正"）。 */
let paintingStrokeId: string | null = null
/** 拖动期间的 id 计数器（不经过 commit，避免污染撤销栈）。 */
let draftSeq = 0

/** 一次涂抹开始：清空累积点。 */
function onStrokeBegin() {
  activeStrokePoints.value = []
  paintingStrokeId = null
}

/**
 * 涂抹过程中的点。
 *
 * ⚠️ **全程用 `setLive`（不写历史）**，松手时 `onStrokeEnd` 一次性 `commit`。
 *
 * 早先的实现是"首点 addStroke + 后续 setLive + 松手先删再加"，
 * 结果**一次涂抹占 3 档撤销**（首点 commit、删除 commit、重新添加 commit），
 * 用户撤销两次会让笔迹以"只有起点"的中间态**复活**。
 * 正确做法是让整个拖拽过程只产生**一档**历史。
 */
function onStrokePoints(pts: StrokePoint[]) {
  if (!hasImage.value) {
    return
  }
  activeStrokePoints.value = [...activeStrokePoints.value, ...pts]
  const points = [...activeStrokePoints.value]

  if (!paintingStrokeId) {
    // 首点：只在状态里放一条"草稿"（setLive 不写历史）
    const draftId = `draft-${++draftSeq}`
    paintingStrokeId = draftId
    editor.setLive((s) => {
      s.strokes = [...s.strokes, { ...paintParams.value, kind: paintKind.value, id: draftId, points }]
    })
    return
  }

  const id = paintingStrokeId
  editor.setLive((s) => {
    s.strokes = s.strokes.map((x) => (x.id === id ? { ...x, points } : x))
  })
}

/**
 * 涂抹结束：把草稿"转正"为正式笔迹（**只写一档历史**）。
 *
 * 做法：一次 `commit` 里同时"移除草稿 + 加入正式 id 的笔迹"。
 * 撤销时这一档会把状态整体还原到"拖拽开始前" —— 符合用户直觉。
 */
function onStrokeEnd() {
  const draftId = paintingStrokeId
  paintingStrokeId = null
  const points = [...activeStrokePoints.value]
  activeStrokePoints.value = []
  if (!draftId) {
    return
  }

  // 把草稿从状态里清掉（setLive，不留历史），再以正式 id 一次性 commit
  editor.setLive((s) => {
    s.strokes = s.strokes.filter((x) => x.id !== draftId)
  })
  if (points.length === 0) {
    return
  }
  editor.addStroke({ ...paintParams.value, kind: paintKind.value, points })
}

/** 删除一条笔迹。 */
function onStrokeRemove(id: string) {
  editor.removeStroke(id)
}

/** 清空所有笔迹。 */
function onStrokesClear() {
  editor.clearStrokes()
}

/**
 * 参数提交（写历史）。
 *
 * # 为什么区域参数改动要"落到笔迹上"
 *
 * 区域参数（滤镜/HSL）改动后必须立刻在画面上可见。但区域本身是一条笔迹，
 * 所以这里：有笔迹就改笔迹，**没有就自动创建一条**（用当前区域框）。
 *
 * ⚠️ 必须自动创建，不能"等用户拖框才生效"：用户的心理模型是
 * "我调了参数 → 画面就变了"。若只改参数不建笔迹，滑块会动而画面纹丝不动
 * —— 看起来像"参数没生效"的功能故障。（这个坑我踩过：预设点了没反应。）
 */
function onPaintPatch(patch: Partial<Omit<Stroke, 'id' | 'kind'>>) {
  paintParams.value = { ...paintParams.value, ...patch }
  paintRegion.value = patch.region ? { ...patch.region } : paintRegion.value

  if (paintKind.value !== 'region') {
    return
  }
  const cur = activeRegionStroke.value
  if (cur) {
    editor.updateStroke(cur.id, patch)
    return
  }
  // 还没有区域笔迹 → 以当前参数 + 当前区域框创建一条，让参数立刻可见
  editor.addStroke({
    ...paintParams.value,
    kind: 'region',
    points: [],
    region: { ...paintRegion.value },
  })
}

/** 参数实时预览（不写历史）。 */
function onPaintLive(patch: Partial<Omit<Stroke, 'id' | 'kind'>>) {
  paintParams.value = { ...paintParams.value, ...patch }
  if (patch.region) {
    paintRegion.value = { ...patch.region }
  }

  if (paintKind.value !== 'region') {
    return
  }
  const cur = activeRegionStroke.value
  if (cur) {
    const id = cur.id
    editor.setLive((s) => {
      s.strokes = s.strokes.map((x) => (x.id === id ? { ...x, ...patch } : x))
    })
  }
}

/** 区域框拖动中的实时预览（不写历史）。 */
function onPaintRegionLive(rect: Rect) {
  paintRegion.value = { ...rect }
  const cur = activeRegionStroke.value
  if (cur) {
    const id = cur.id
    editor.setLive((s) => {
      s.strokes = s.strokes.map((x) => (x.id === id ? { ...x, region: { ...rect } } : x))
    })
  }
}

/**
 * 区域框确定（写历史）。
 *
 * 没有区域笔迹则**创建一条** —— 这样"局部调整"这个工具不需要用户额外
 * 点"新建"，拖出框就已经生效。已有则更新。
 */
function onPaintRegionCommit(rect: Rect) {
  paintRegion.value = { ...rect }
  const cur = activeRegionStroke.value
  if (cur) {
    editor.updateStroke(cur.id, { region: { ...rect } })
    return
  }
  editor.addStroke({
    ...paintParams.value,
    kind: 'region',
    points: [],
    region: { ...rect },
  })
}

// ============ 美颜（磨皮 / 液化）============

/**
 * 当前页签（磨皮 / 液化）。
 *
 * ⚠️ 状态必须放在**父级**：切到其他工具时 `BeautyPanel` 会被 `v-else-if`
 * 卸载，组件内的 ref 随之丢失 —— 用户切回来会发现页签被重置。
 * 与涂抹面板的 `paintKind`、图层面板的 `selectedElementId` 同理。
 */
const beautyTab = ref<'smooth' | 'liquify'>('smooth')

/** 磨皮参数提交（写历史）。 */
function onSmoothCommit(patch: Partial<SmoothConfig>) {
  editor.commit((s) => {
    s.smooth = { ...s.smooth, ...patch }
  })
}

/** 磨皮参数实时预览（不写历史）。 */
function onSmoothLive(patch: Partial<SmoothConfig>) {
  editor.setLive((s) => {
    s.smooth = { ...s.smooth, ...patch }
  })
}

/** 当前液化工具类型。 */
const liquifyKind = ref<LiquifyKind>('push')

/**
 * 当前液化参数。
 *
 * 与"已有操作"分开：还没拖动时也要能预览笔刷大小（圆圈），
 * 所以需要一份"待用参数"。与涂抹面板同理。
 */
const liquifyParams = ref<Omit<LiquifyOp, 'id'>>({
  ...DEFAULT_LIQUIFY,
  x: 0.5,
  y: 0.5,
})

/** 正在拖动的液化操作 id（拖动期间是草稿，松手时转正）。 */
let liquifyOpId: string | null = null

function onLiquifyKind(kind: LiquifyKind) {
  liquifyKind.value = kind
  // 切工具时把位移/强度复位：`push` 靠位移生效、`expand`/`contract` 靠强度，
  // 不复位会让"上一次拖动的位移"残留在新工具的参数里（看起来像自动变形了）
  liquifyParams.value = { ...liquifyParams.value, dx: 0, dy: 0 }
}

function onLiquifyParams(patch: Partial<Omit<LiquifyOp, 'id'>>) {
  liquifyParams.value = { ...liquifyParams.value, ...patch }
}

function onLiquifyParamsLive(patch: Partial<Omit<LiquifyOp, 'id'>>) {
  liquifyParams.value = { ...liquifyParams.value, ...patch }
}

/**
 * 拖动开始：创建一条液化操作（含起点，位移为 0）。
 *
 * 与笔迹同理：先创建再实时改，让一次拖拽恰好一档撤销。
 */
function onLiquifyBegin(point: { x: number; y: number }) {
  if (!hasImage.value) {
    return
  }
  liquifyParams.value = { ...liquifyParams.value, x: point.x, y: point.y, dx: 0, dy: 0 }
  // 草稿：只在状态里放一条（setLive 不写历史，见 onStrokePoints 的说明）
  const draftId = `draft-liq-${++draftSeq}`
  liquifyOpId = draftId
  const draft: LiquifyOp = {
    ...liquifyParams.value,
    kind: liquifyKind.value,
    id: draftId,
    x: point.x,
    y: point.y,
    dx: 0,
    dy: 0,
  }
  editor.setLive((s) => {
    s.liquify = [...s.liquify, draft]
  })
}

/** 拖动中：实时更新位移（不写历史）。 */
function onLiquifyMove(dx: number, dy: number) {
  const id = liquifyOpId
  if (!id) {
    return
  }
  liquifyParams.value = { ...liquifyParams.value, dx, dy }
  editor.setLive((s) => {
    s.liquify = s.liquify.map((o) => (o.id === id ? { ...o, dx, dy } : o))
  })
}

/**
 * 拖动结束：草稿转正（**只写一档历史**）。
 *
 * 位移为 0 的操作（点一下没拖动）直接丢弃 —— 留着它既没有视觉效果，
 * 又会让操作列表里出现莫名其妙的空条目。
 */
function onLiquifyEnd() {
  const draftId = liquifyOpId
  liquifyOpId = null
  if (!draftId) {
    return
  }
  const cur = editor.state.value.liquify.find((o) => o.id === draftId)
  const finalDx = cur?.dx ?? 0
  const finalDy = cur?.dy ?? 0
  const px0 = cur?.x ?? liquifyParams.value.x
  const py0 = cur?.y ?? liquifyParams.value.y

  // 清掉草稿（setLive，不留历史）
  editor.setLive((s) => {
    s.liquify = s.liquify.filter((o) => o.id !== draftId)
  })

  // 只有真正产生形变才留档（一次性 commit，占一档历史）
  if (Math.abs(finalDx) > 1e-6 || Math.abs(finalDy) > 1e-6) {
    editor.addLiquify({
      ...liquifyParams.value,
      kind: liquifyKind.value,
      x: px0,
      y: py0,
      dx: finalDx,
      dy: finalDy,
    })
  }
}

function onLiquifyRemove(id: string) {
  editor.removeLiquify(id)
}

function onLiquifyClear() {
  editor.clearLiquify()
}

// ============ AI 图像（智能消除 / 扩图 / 涂抹抠图）============

const aiStatus = ref<{
  modelsDir: string
  runtime: boolean
  models: Record<string, { label: string; ready: boolean; sizeMb: number; downloadMb: number }>
} | null>(null)
const eraseDownloading = ref(false)
let unlistenAiProgress: (() => void) | undefined

/** 读取 AI 环境状态（未装解释器时也返回结构，供界面渲染引导）。 */
async function refreshAiStatus() {
  try {
    aiStatus.value = await getTauriAPI().aiImageStatus()
  } catch {
    aiStatus.value = null
  }
}

/**
 * 确保模型已下载（幂等）。下载过程由后端推送 `ai-progress` 事件。
 */
async function ensureAiModel(model: 'sam' | 'lama' | 'face-hyperswap' | 'face-hyperswap_1a') {
  if (eraseDownloading.value) { return }
  // 守卫同 `runCutout`：模型下载发生在桌面客户端所在的主机上。
  if (!isTauri()) {
    errorMsg.value = '该功能需要桌面端支持（AI 模型需在本地下载）'
    return
  }
  eraseDownloading.value = true
  errorMsg.value = ''
  try {
    await getTauriAPI().aiModelEnsure(model)
    await refreshAiStatus()
  } catch (e: any) {
    errorMsg.value = e?.message || String(e)
  } finally {
    eraseDownloading.value = false
  }
}

// ---- 智能消除 / 扩图 ----

const eraseMode = ref<EraseMode>('erase')
const eraseBrushSize = ref(0.05)
const eraseExpand = ref(0.25)
const eraseRunning = ref(false)
const eraseProgressMessage = ref('')
const eraseDoneMessage = ref('')
const eraseHasMask = ref(false)
/** 数值变化即触发叠层清空（用它而非 ref<boolean>：连续清空也能触发 watch）。 */
const eraseClearToken = ref(0)
const eraseOverlayRef = ref<InstanceType<typeof EraseOverlay> | null>(null)

function onEraseMode(m: EraseMode) {
  eraseMode.value = m
  eraseDoneMessage.value = ''
}

/**
 * 把编辑器的**当前合成结果**导出成 PNG base64，供 AI 处理。
 *
 * # 为什么用编辑器画布而不是原始文件
 *
 * 用户可能已经调过滤镜/裁过图/涂过东西，AI 应该基于"他看到的画面"处理，
 * 而不是磁盘上的原图 —— 否则消除后的结果会和当前预览对不上。
 */
async function currentCanvasBase64(): Promise<string> {
  const c = editorCanvas.value
  if (!c) {
    throw new Error('画布未就绪')
  }
  return c.toDataURL('image/png')
}

/** 执行消除 / 扩图。 */
async function runErase() {
  if (eraseRunning.value) { return }
  if (!isTauri()) {
    errorMsg.value = '智能消除需要桌面端支持（依赖本地 AI 模型）'
    return
  }

  // 消除模式必须先涂（扩图模式不需要蒙版）
  if (eraseMode.value === 'erase' && !eraseHasMask.value) {
    errorMsg.value = '请先在图上涂抹要消除的区域'
    return
  }

  eraseRunning.value = true
  errorMsg.value = ''
  eraseProgressMessage.value = ''
  eraseDoneMessage.value = ''

  try {
    const imageB64 = await currentCanvasBase64()
    let maskB64: string | null = null
    if (eraseMode.value === 'erase') {
      maskB64 = eraseOverlayRef.value?.exportMask() ?? null
      if (!maskB64) {
        throw new Error('无法读取涂抹蒙版')
      }
    }

    const outPath = await getTauriAPI().aiLamaInpaint(
      imageB64,
      maskB64,
      eraseMode.value === 'expand' ? eraseExpand.value : undefined,
    )

    const url = await resolveImageUrl(outPath)
    if (!url) {
      throw new Error('无法读取处理结果')
    }
    await editor.loadImage(url)
    // 结果作为新的"原始文件"，便于继续处理
    originalFilePath.value = outPath
    sourceUrl.value = url

    if (eraseMode.value === 'erase') {
      // 消除后清空涂抹（画面已经变了，旧蒙版不再对应）
      eraseClearToken.value++
      eraseHasMask.value = false
      eraseDoneMessage.value = '已消除所选区域'
    } else {
      eraseDoneMessage.value = '已扩展画面'
    }
  } catch (e: any) {
    errorMsg.value = e?.message || String(e) || '处理失败'
  } finally {
    eraseRunning.value = false
    eraseProgressMessage.value = ''
  }
}

async function cancelErase() {
  await getTauriAPI().aiCancel()
}

// ---- AI 换脸 ----

/** 源脸（要换成的脸）的 base64 与预览地址。 */
const swapSourceBase64 = ref('')
const swapSourcePreview = ref('')
/** 换脸模型。1a 保身份（默认）/ 1c 高画质，均为 256 原生。 */
const swapModel = ref<'hyperswap_1a' | 'hyperswap'>('hyperswap_1a')
const swapRunning = ref(false)
const swapProgressMessage = ref('')
const swapDoneMessage = ref('')

/** 选择源脸照片（本地文件 → base64）。 */
function pickSwapSource() {
  const input = document.createElement('input')
  input.type = 'file'
  input.accept = 'image/*'
  input.onchange = () => {
    const file = input.files?.[0]
    if (!file) { return }
    const reader = new FileReader()
    reader.onload = () => {
      const dataUrl = String(reader.result || '')
      swapSourceBase64.value = dataUrl
      swapSourcePreview.value = dataUrl
      swapDoneMessage.value = ''
    }
    reader.readAsDataURL(file)
  }
  input.click()
}

/** 执行换脸：源脸 → 画布中最大的人脸。 */
async function runSwap() {
  if (swapRunning.value) { return }
  if (!isTauri()) {
    errorMsg.value = 'AI 换脸需要桌面端支持（依赖本地 AI 模型）'
    return
  }
  if (!swapSourceBase64.value) {
    errorMsg.value = '请先选择一张源脸照片'
    return
  }

  swapRunning.value = true
  errorMsg.value = ''
  swapProgressMessage.value = ''
  swapDoneMessage.value = ''

  try {
    const targetB64 = await currentCanvasBase64()
    const outPath = await getTauriAPI().aiFaceSwap(targetB64, swapSourceBase64.value, false, swapModel.value)

    const url = await resolveImageUrl(outPath)
    if (!url) {
      throw new Error('无法读取处理结果')
    }
    await editor.loadImage(url)
    originalFilePath.value = outPath
    sourceUrl.value = url
    swapDoneMessage.value = '换脸完成'
  } catch (e: any) {
    errorMsg.value = e?.message || String(e) || '换脸失败'
  } finally {
    swapRunning.value = false
    swapProgressMessage.value = ''
  }
}

async function cancelSwap() {
  await getTauriAPI().aiCancel()
}

// ---- 涂抹抠图（SAM 点提示）----

/** 抠图方式：一键抠图（rembg）/ 涂抹抠图（SAM）。 */
const cutoutMode = ref<'auto' | 'sam'>('auto')
const samPoints = ref<SamPoint[]>([])
const samRunning = ref(false)

function onSamAddPoint(p: SamPoint) {
  samPoints.value = [...samPoints.value, p]
}

function clearSamPoints() {
  samPoints.value = []
}

/**
 * 用 SAM 点提示抠图：把点送给后端 → 得到蒙版 → 把蒙版应用到 alpha 通道。
 *
 * # 为什么"蒙版应用到 alpha"而不是后端直接返回抠好的图
 *
 * 抠图的本质是"哪块像素保留"，即 alpha 通道。后端只负责算出蒙版
 * （这是模型唯一的产出），把它应用到原图是**纯像素操作**，
 * 前端 canvas 一行就能做完 —— 让后端再做一遍等于多传一次大图。
 */
async function runSamCutout() {
  if (!hasImage.value || samRunning.value) { return }
  if (!isTauri()) {
    errorMsg.value = '涂抹抠图需要桌面端支持（依赖本地 AI 模型）'
    return
  }
  if (samPoints.value.length === 0) {
    errorMsg.value = '请先在主体上点击（右键可排除多余部分）'
    return
  }

  samRunning.value = true
  errorMsg.value = ''
  progressMessage.value = ''

  try {
    const imageB64 = await currentCanvasBase64()
    const points = samPoints.value.map((p) => [p.x, p.y, p.label] as [number, number, number])
    const maskPath = await getTauriAPI().aiSamSegment(imageB64, points)

    const maskUrl = await resolveImageUrl(maskPath)
    if (!maskUrl) {
      throw new Error('无法读取分割结果')
    }

    // 把蒙版作为 alpha 应用到当前画布：蒙版白处保留、黑处透明
    const applied = await applyMaskAsAlpha(editorCanvas.value!, maskUrl)
    if (!applied) {
      throw new Error('应用蒙版失败')
    }

    // 合成结果已是新图，直接作为主体载入
    await editor.loadImage(applied)
    sourceUrl.value = applied
    samPoints.value = []
    cutoutDone.value = true
  } catch (e: any) {
    errorMsg.value = e?.message || String(e) || '分割失败'
  } finally {
    samRunning.value = false
  }
}

/**
 * 把灰度蒙版写进图片的 alpha 通道，返回 data URL。
 *
 * 蒙版是"白=前景"，所以 alpha 直接取蒙版的灰度值（白→255 不透明）。
 * 先做一次**软化**（对蒙版轻微模糊）再取 alpha：SAM 的边缘是硬二值的，
 * 直接套用会留下明显的锯齿边（人眼对轮廓锯齿极敏感）。
 */
function applyMaskAsAlpha(srcCanvas: HTMLCanvasElement, maskUrl: string): Promise<string> {
  return new Promise((resolve) => {
    const img = new Image()
    img.onload = () => {
      const w = srcCanvas.width
      const h = srcCanvas.height
      const out = document.createElement('canvas')
      out.width = w
      out.height = h
      const ctx = out.getContext('2d')!
      ctx.drawImage(srcCanvas, 0, 0)

      // 蒙版缩放到画布尺寸，取灰度作 alpha
      const mc = document.createElement('canvas')
      mc.width = w
      mc.height = h
      const mctx = mc.getContext('2d')!
      mctx.drawImage(img, 0, 0, w, h)

      const src = ctx.getImageData(0, 0, w, h)
      const mask = mctx.getImageData(0, 0, w, h)
      for (let i = 0; i < src.data.length; i += 4) {
        // 蒙版灰度 → alpha（保留原始 alpha 的相乘关系）
        const m = mask.data[i]
        src.data[i + 3] = Math.round((src.data[i + 3] * m) / 255)
      }
      ctx.putImageData(src, 0, 0)
      resolve(out.toDataURL('image/png'))
    }
    img.onerror = () => resolve('')
    img.src = maskUrl
  })
}

// ============ 状态栏 ============

const sourceSizeLabel = computed(() => {
  const { w, h } = editor.sourceSize.value
  return w > 0 && h > 0 ? `${w}×${h}` : ''
})

const bgLabel = computed(() => {
  const k = editor.state.value.background.kind
  const map: Record<string, string> = {
    transparent: '透明背景',
    color: '纯色背景',
    gradient: '渐变背景',
    image: '图片背景',
  }
  return map[k] || ''
})
</script>

<style scoped>
.bg-picker-select {
  font-size: 10px;
  color: var(--color-base-content, #1f2937);
}
.bg-picker-select option {
  color: var(--color-base-content, #1f2937);
  background: var(--color-base-100, #ffffff);
}
</style>