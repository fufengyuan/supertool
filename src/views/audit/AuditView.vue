<template>
  <div class="h-full flex flex-col bg-base-200 text-base-content">
    <div class="flex-1 min-h-0 bg-base-100 rounded-box overflow-hidden flex flex-col">
      <!-- 头部：标题 + 筛选 -->
      <!-- flex-wrap：窄屏（移动端）下标题与三个筛选器挤一行会把标题压成竖排、
           筛选器被 flex 压缩到裁字，故允许换行 -->
      <div class="flex flex-wrap items-center gap-3 px-4 py-3 border-b border-base-content/10">
        <h3 class="text-sm font-semibold flex items-center gap-2 shrink-0">
          <SvgIcon name="fileText" size="16" class="text-primary" /> 操作审计
        </h3>
        <div class="flex flex-wrap items-center gap-2 ml-4 min-w-0">
          <select v-model="actorFilter" class="select select-sm select-bordered h-8 min-h-0 w-auto shrink-0 text-xs" @change="load">
            <option value="">全部发起方</option>
            <option value="cli">CLI</option>
            <option value="gui">GUI</option>
            <option value="ai">AI</option>
            <option value="user">用户</option>
          </select>
          <select v-model="resultFilter" class="select select-sm select-bordered h-8 min-h-0 w-auto shrink-0 text-xs" @change="load">
            <option value="">全部结果</option>
            <option value="success">成功</option>
            <option value="failed">失败</option>
            <option value="blocked">被拦截</option>
          </select>
          <!-- 来源筛选：运维最关心「有没有人从公网操作」 -->
          <select v-model="sourceFilter" class="select select-sm select-bordered h-8 min-h-0 w-auto shrink-0 text-xs" @change="load">
            <option value="">全部来源</option>
            <option value="local">本机</option>
            <option value="lan">局域网</option>
            <option value="tunnel">公网隧道</option>
            <option value="self">系统自动</option>
          </select>
          <button class="btn btn-ghost btn-sm" @click="load" title="刷新"><SvgIcon name="refresh" size="14" /></button>
        </div>
        <span class="ml-auto text-xs text-base-content/50">{{ visibleEntries.length }} 条记录</span>
      </div>

      <!-- 列表 -->
      <div class="flex-1 overflow-y-auto" ref="listRef">
        <div v-if="loading" class="flex items-center justify-center h-full text-base-content/40 text-sm">加载中...</div>
        <div v-else-if="entries.length === 0" class="flex items-center justify-center h-full text-base-content/40 text-sm">
          暂无审计记录（CLI 写操作会自动记录）
        </div>
        <div v-else class="divide-y divide-base-content/5">
          <div
            v-for="e in visibleEntries"
            :key="e.id"
            class="px-4 py-2.5 hover:bg-base-200/50 transition-colors"
          >
            <div class="flex items-center gap-2 text-xs">
              <span class="shrink-0 w-4 flex justify-center" :class="{ 'text-success': e.result === 'success', 'text-error': e.result === 'failed', 'text-warning': e.result === 'blocked' }">
                <SvgIcon :name="statusIconName(e.result)" size="12" />
              </span>
              <span class="shrink-0 font-mono text-base-content/50">{{ e.createdAt }}</span>
              <span class="shrink-0 badge badge-xs" :class="actorBadgeClass(e.actorType)">{{ e.actorType }}</span>
              <!-- 来源徽标：公网来源高亮，便于一眼扫出可疑操作 -->
              <span
                v-if="e.sourceKind"
                class="shrink-0 badge badge-xs"
                :class="sourceBadgeClass(e.sourceKind)"
                :title="e.sourceIp ? `来源 IP: ${e.sourceIp}` : ''"
              >{{ sourceLabel(e.sourceKind) }}</span>
              <span v-if="e.sourceIp && e.sourceKind === 'tunnel'" class="shrink-0 font-mono text-[10px] text-warning/80">{{ e.sourceIp }}</span>
              <span class="shrink-0 text-base-content/40 font-mono">{{ e.durationMs }}ms</span>
            </div>
            <div class="mt-1 ml-6 font-mono text-[11px] text-base-content/80 break-all leading-relaxed" :title="e.command">
              {{ e.command }}
            </div>
          </div>
          <div v-if="hasMore" class="px-4 py-2.5 flex justify-center">
            <button class="btn btn-ghost btn-xs" :disabled="loadingMore" @click="loadMore">
              {{ loadingMore ? '加载中...' : '加载更多' }}
            </button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, onMounted } from 'vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { getTauriAPI } from '../../utils/tauri-api'

interface AuditEntry {
  id: number
  actorType: string
  actorName: string
  command: string
  argsJson: string
  target: string
  result: string
  durationMs: number
  createdAt: string
  /** 来源 IP（隧道场景为真实客户端 IP）。老记录可能为空。 */
  sourceIp?: string
  /** 来源类别：local / lan / tunnel / self。 */
  sourceKind?: string
}

const entries = ref<AuditEntry[]>([])
const actorFilter = ref('')
const resultFilter = ref('')
/**
 * 来源筛选（local / lan / tunnel / self）。
 *
 * **前端本地筛选**而非再打一次后端：审计列表一次就加载 200 条，
 * 本地过滤既即时又省一次往返；后端 `source_kind` 索引化留待数据量真变大再说。
 */
const sourceFilter = ref('')

/** 应用来源筛选后的列表（其他筛选仍由后端处理）。 */
const visibleEntries = computed(() =>
  sourceFilter.value
    ? entries.value.filter((e) => e.sourceKind === sourceFilter.value)
    : entries.value,
)

/** 来源中文名。 */
function sourceLabel(kind: string): string {
  switch (kind) {
    case 'local': return '本机'
    case 'lan': return '局域网'
    case 'tunnel': return '公网'
    case 'self': return '系统'
    default: return kind
  }
}

/** 来源徽标样式：公网来源用警示色，便于一眼扫出可疑操作。 */
function sourceBadgeClass(kind: string): string {
  switch (kind) {
    case 'tunnel': return 'badge-warning'
    case 'lan': return 'badge-info'
    case 'local': return 'badge-ghost'
    default: return 'badge-ghost'
  }
}
const loading = ref(false)
const loadingMore = ref(false)
const PAGE_SIZE = 200

function statusIconName(result: string): string {
  return result === 'success' ? 'check' : result === 'failed' ? 'x' : result === 'blocked' ? 'ban' : 'minus'
}

function actorBadgeClass(actor: string): string {
  switch (actor) {
    case 'ai': return 'badge-info'
    case 'cli': return 'badge-primary'
    case 'gui': return 'badge-success'
    default: return 'badge-ghost'
  }
}

async function load() {
  loading.value = true
  try {
    const res = await getTauriAPI().auditList(
      actorFilter.value || undefined,
      resultFilter.value || undefined,
      PAGE_SIZE,
      0,
    )
    // ⚠️ `auditList` 走 `tauriCall`，其契约是「**返回已解包的 data**、失败抛错」，
    // 不是 `{success, data}` 信封。原先按 `res?.success` 判断 →
    // 该字段恒为 undefined → 永远走 `: []` 分支 →
    // **API 明明返回了数据，页面却显示「0 条记录」**（2026-10-14 实测：
    // 直连 `audit_list` 得 5 条、首条 `auth_login`，页面却是 0 条）。
    // 失败路径由下面的 catch 负责。
    entries.value = Array.isArray(res) ? res : (res?.data ?? [])
  } catch (e) {
    entries.value = []
    console.error('audit load failed:', e)
  } finally {
    loading.value = false
  }
}

// 加载更多（分页，审计日志多时可查看早期记录）
async function loadMore() {
  if (loadingMore.value) {return}
  loadingMore.value = true
  try {
    const res = await getTauriAPI().auditList(
      actorFilter.value || undefined,
      resultFilter.value || undefined,
      PAGE_SIZE,
      entries.value.length,
    )
    // 同上：`tauriCall` 已解包，直接拿数组（兼容旧信封形态以防万一）
    const more = Array.isArray(res) ? res : (res?.data ?? [])
    entries.value = [...entries.value, ...more]
    hasMore.value = more.length >= PAGE_SIZE
  } catch (e) {
    console.error('audit load more failed:', e)
  } finally {
    loadingMore.value = false
  }
}

const hasMore = ref(true)

onMounted(load)
</script>
