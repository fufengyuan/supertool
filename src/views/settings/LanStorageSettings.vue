<!--
  局域网/IM 存储占用与清理。

  ## 为什么单独一个卡片

  局域网传输与 IM 会把收到的文件落在 `~/.supertool` 下的几个目录里，长期使用只增不减
  （2026-11-26 审计 `docs/lan-audit/08-resource-leaks.md`）。用户需要一个地方
  看到「这些目录占了多少」，并能清掉能安全清的。

  ## 核心设计：绝不自动删用户收到的文件

  实测用户的 `lan_temp` 里放着他传过的 `微信图片_*.jpg`，`received_files` 里有
  `AGENTS.md`、截图。这些是**用户内容，可能是唯一副本**。

  因此这里把目录分成两类，界面上也明确标注：
  - **用户内容**（received_files / lan_temp / im_received）：只显示占用，清理按钮不碰；
  - **可清理**（tmp / 未被引用的旧头像）：可以清。

  后端 `lan_storage` 用 `auto_cleanable` 字段表达这个区分，前端只做展示，
  不自己决定删什么 —— 避免"前端判断 + 后端执行"两处逻辑漂移。
-->
<template>
  <div class="space-y-4">
    <div class="flex items-start justify-between gap-3">
      <div>
        <h3 class="text-sm font-semibold m-0 text-base-content">局域网 / 消息文件占用</h3>
        <p class="text-[11px] text-base-content/50 mt-1 m-0">
          显示接收文件、临时中转、头像等目录的占用。清理只会删除程序临时文件与旧头像，
          <span class="text-warning font-medium">不会删除你收到或发送过的任何文件</span>。
        </p>
      </div>
      <button class="btn btn-sm btn-outline shrink-0" :disabled="loading" @click="load">
        <SvgIcon name="refresh" size="14" :class="{ 'animate-spin': loading }" />
        <span>刷新</span>
      </button>
    </div>

    <!-- 汇总 -->
    <div v-if="usage" class="flex items-center gap-4 px-4 py-3 rounded-xl bg-base-200/50 border border-base-content/10">
      <div>
        <div class="text-[11px] text-base-content/50">合计占用</div>
        <div class="text-lg font-semibold tabular-nums text-base-content">{{ usage.totalBytesText }}</div>
      </div>
      <div class="text-[11px] text-base-content/40">共 {{ usage.totalFiles }} 个文件</div>
    </div>

    <!-- 目录明细 -->
    <div v-if="usage" class="space-y-1.5">
      <div
        v-for="d in usage.dirs"
        :key="d.name"
        class="flex items-center gap-3 px-3 py-2 rounded-lg border"
        :class="d.autoCleanable
          ? 'bg-success/5 border-success/20'
          : 'bg-base-200/40 border-base-content/10'"
      >
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2">
            <span class="text-xs font-medium text-base-content/85">{{ d.name }}</span>
            <span
              class="text-[10px] px-1.5 py-px rounded-full"
              :class="d.autoCleanable
                ? 'bg-success/15 text-success'
                : 'bg-base-content/10 text-base-content/50'"
            >
              {{ d.autoCleanable ? '可自动清理' : '用户内容·不自动删' }}
            </span>
          </div>
          <div class="text-[10px] text-base-content/45 truncate mt-0.5" :title="d.note">{{ d.note }}</div>
        </div>
        <div class="text-right shrink-0">
          <div class="text-xs tabular-nums text-base-content/80">{{ formatBytes(d.totalBytes) }}</div>
          <div class="text-[10px] text-base-content/40">{{ d.fileCount }} 文件</div>
        </div>
      </div>
    </div>

    <!-- 清理操作 -->
    <div class="flex items-center gap-3 flex-wrap pt-1">
      <select v-model.number="tmpAgeHours" class="select select-sm select-bordered w-44">
        <option :value="1">临时文件：超过 1 小时</option>
        <option :value="24">临时文件：超过 1 天</option>
        <option :value="168">临时文件：超过 7 天</option>
        <option :value="720">临时文件：超过 30 天</option>
      </select>
      <button class="btn btn-sm btn-primary" :disabled="cleaning" @click="doCleanup">
        <SvgIcon name="trash" size="14" />
        <span>{{ cleaning ? '清理中…' : '清理可安全删除的文件' }}</span>
      </button>
      <span v-if="lastResult" class="text-[11px] text-success">
        已释放 {{ lastResult.freedText }}（{{ lastResult.removedFiles }} 个文件）
      </span>
    </div>

    <p v-if="error" class="text-[11px] text-error m-0">{{ error }}</p>
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted } from 'vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { getTauriAPI } from '@/utils/tauri-api'

const loading = ref(false)
const cleaning = ref(false)
const error = ref('')
const usage = ref<any>(null)
const lastResult = ref<any>(null)
const tmpAgeHours = ref(24)

function formatBytes(bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let v = bytes
  let i = 0
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++ }
  return i === 0 ? `${bytes} ${units[0]}` : `${v.toFixed(1)} ${units[i]}`
}

async function load() {
  loading.value = true
  error.value = ''
  try {
    usage.value = await getTauriAPI().lanGetStorageUsage()
  } catch (e: any) {
    error.value = e?.message || String(e)
  } finally {
    loading.value = false
  }
}

async function doCleanup() {
  cleaning.value = true
  error.value = ''
  lastResult.value = null
  try {
    const r = await getTauriAPI().lanCleanupStorage(tmpAgeHours.value)
    lastResult.value = r
    await load()
  } catch (e: any) {
    error.value = e?.message || String(e)
  } finally {
    cleaning.value = false
  }
}

onMounted(load)
</script>
