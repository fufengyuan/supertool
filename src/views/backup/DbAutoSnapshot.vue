<!--
  数据库自动快照管理。

  ## 为什么单独做一块，并且文案要这么写

  2026-12-03 用户报障：「自动备份功能都已经关闭了，还在不断的自动备份，你这开关是假的吗」

  查下去发现**根因是两套机制被混为一谈**：

  | 机制 | 触发时机 | 用户的开关 | 位置 |
  |---|---|---|---|
  | 「自动备份」 | 每天到点，生成 `.nb3` 备份包 | ✅ `auto_backup_enabled` | 本页上方 |
  | 「数据库自动快照」 | **每次打开数据库**，复制 `supertool.db` | ❌ 原本**没有**开关 | 就是这个组件 |

  用户关掉的是第一个，而实际占掉 4GB 的是第二个。原实现理由正当
  （升级前快照防丢数据），但**无法关闭 + 不限频 + 不防大库**，结果把
  820MB 的主库在 1 分钟内复制了 5 份。

  所以这里的文案必须把两者关系写清楚，否则用户会以为「又是同一个开关」。
-->
<template>
  <div class="space-y-3">
    <div class="flex items-start justify-between gap-3">
      <div>
        <h4 class="text-sm font-semibold m-0 text-base-content flex items-center gap-2">
          数据库自动快照
          <span class="text-[10px] font-normal px-1.5 py-px rounded-full bg-base-content/10 text-base-content/55">
            与上方的「自动备份」不是同一个功能
          </span>
        </h4>
        <p class="text-[11px] text-base-content/50 mt-1 m-0 leading-relaxed">
          每次<strong>打开数据库</strong>时自动复制一份 <code class="text-[10px]">supertool.db</code> 作为快照，
          用于升级/迁移失败时回退。它与按时间触发的「自动备份」相互独立。
        </p>
      </div>
      <button class="btn btn-xs btn-outline shrink-0" :disabled="loading" @click="load">
        <SvgIcon name="refresh" size="12" :class="{ 'animate-spin': loading }" />
        <span>刷新</span>
      </button>
    </div>

    <!-- 状态与体积 -->
    <div v-if="info" class="flex items-center gap-4 flex-wrap px-3 py-2.5 rounded-lg bg-base-200/40 border border-base-content/10">
      <div class="flex items-center gap-2">
        <span class="text-[11px] text-base-content/50">状态</span>
        <span class="text-[11px] font-medium" :class="info.disabled ? 'text-base-content/50' : 'text-success'">
          {{ info.disabled ? '已关闭' : '已开启' }}
        </span>
      </div>
      <div class="flex items-center gap-2">
        <span class="text-[11px] text-base-content/50">占用</span>
        <span class="text-[11px] font-medium tabular-nums" :class="info.totalBytes > 0 ? 'text-warning' : 'text-base-content/70'">
          {{ info.totalText }}（{{ info.snapshots.length }} 份）
        </span>
      </div>
      <div class="text-[10px] text-base-content/40">
        仅在库 &lt; {{ formatBytes(info.maxBytes) }} 时快照，最多保留 {{ info.keep }} 份
      </div>
    </div>

    <!-- 快照列表 -->
    <div v-if="info && info.snapshots.length" class="space-y-1 max-h-40 overflow-auto">
      <div
        v-for="s in info.snapshots"
        :key="s.path"
        class="flex items-center gap-2 px-2.5 py-1.5 rounded-md bg-base-200/30 text-[11px]"
      >
        <SvgIcon name="database" size="12" class="text-base-content/40 shrink-0" />
        <span class="truncate text-base-content/70">{{ s.name }}</span>
        <span class="ml-auto tabular-nums text-base-content/50 shrink-0">{{ s.sizeText }}</span>
      </div>
    </div>
    <p v-else-if="info" class="text-[11px] text-base-content/40 m-0">暂无快照。</p>

    <!-- 操作 -->
    <div class="flex items-center gap-2 flex-wrap pt-0.5">
      <button class="btn btn-xs" :class="info?.disabled ? 'btn-success' : 'btn-ghost'" @click="toggle">
        {{ info?.disabled ? '开启自动快照' : '关闭自动快照' }}
      </button>
      <button
        v-if="info && info.snapshots.length"
        class="btn btn-xs btn-ghost text-error"
        :disabled="clearing"
        @click="clearAll"
      >
        {{ clearing ? '清理中…' : `清理全部快照（释放 ${info.totalText}）` }}
      </button>
      <span v-if="lastMsg" class="text-[11px] text-success">{{ lastMsg }}</span>
    </div>

    <p v-if="error" class="text-[11px] text-error m-0">{{ error }}</p>
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted } from 'vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { getTauriAPI } from '@/utils/tauri-api'

const info = ref<any>(null)
const loading = ref(false)
const clearing = ref(false)
const error = ref('')
const lastMsg = ref('')

function formatBytes(bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB']
  let v = bytes
  let i = 0
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++ }
  return i === 0 ? `${bytes} ${units[0]}` : `${v.toFixed(1)} ${units[i]}`
}

async function load() {
  loading.value = true
  error.value = ''
  try {
    info.value = await getTauriAPI().dbAutoSnapshotList()
  } catch (e: any) {
    error.value = e?.message || String(e)
  } finally {
    loading.value = false
  }
}

async function toggle() {
  if (!info.value) { return }
  error.value = ''
  lastMsg.value = ''
  try {
    await getTauriAPI().dbAutoSnapshotSetDisabled(!info.value.disabled)
    lastMsg.value = info.value.disabled ? '已开启' : '已关闭'
    await load()
  } catch (e: any) {
    error.value = e?.message || String(e)
  }
}

async function clearAll() {
  clearing.value = true
  error.value = ''
  lastMsg.value = ''
  try {
    const r = await getTauriAPI().dbAutoSnapshotClear()
    lastMsg.value = `已清理 ${r.removed} 份，释放 ${r.freedText}`
    await load()
  } catch (e: any) {
    error.value = e?.message || String(e)
  } finally {
    clearing.value = false
  }
}

onMounted(load)
</script>
