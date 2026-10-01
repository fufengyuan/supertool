<template>
  <div class="flex flex-col h-full min-h-0 overflow-hidden bg-base-100">
    <!-- 头部 -->
    <div class="flex items-center justify-between px-3 h-9 border-b border-base-content/10 bg-base-200/60 shrink-0">
      <div class="flex items-center gap-1.5 text-[11px] font-semibold text-base-content/70 min-w-0">
        <SvgIcon name="info" size="13" />
        <span class="truncate">{{ tableName || '对象信息' }}</span>
      </div>
      <button class="ng-tb-btn" title="刷新信息" @click="reload" :disabled="loading">
        <SvgIcon name="refresh" size="13" :class="{ 'animate-spin': loading }" />
      </button>
    </div>

    <div v-if="loading && !meta" class="flex items-center justify-center gap-2 py-10 text-base-content/50 text-xs">
      <span class="loading loading-spinner loading-sm"></span> 加载中...
    </div>

    <div v-else-if="meta" class="ng-scroll flex-1 overflow-y-auto px-3 py-2.5 text-[11px] leading-relaxed">
      <!-- 表级属性 -->
      <section class="mb-4">
        <h4 class="ng-group-title">表属性</h4>
        <dl class="ng-kv">
          <div class="ng-kv-row"><dt>表名</dt><dd :title="meta.tableName">{{ meta.tableName }}</dd></div>
          <div class="ng-kv-row"><dt>行数</dt><dd :title="meta.rowCountExact ? '精确行数' : 'MySQL 估算值'">{{ formatCount(meta.rowCount, meta.rowCountExact) }}</dd></div>
          <div class="ng-kv-row" v-if="meta.engine"><dt>引擎</dt><dd>{{ meta.engine }}</dd></div>
          <div class="ng-kv-row" v-if="meta.charset"><dt>字符集</dt><dd>{{ meta.charset }}</dd></div>
          <div class="ng-kv-row" v-if="meta.collation"><dt>排序规则</dt><dd :title="meta.collation" class="truncate">{{ meta.collation }}</dd></div>
          <div class="ng-kv-row" v-if="meta.dataSize != null"><dt>数据大小</dt><dd>{{ formatBytes(meta.dataSize) }}</dd></div>
          <div class="ng-kv-row" v-if="meta.createdAt"><dt>创建时间</dt><dd>{{ meta.createdAt }}</dd></div>
          <div class="ng-kv-row" v-if="meta.updatedAt"><dt>更新时间</dt><dd>{{ meta.updatedAt }}</dd></div>
          <div class="ng-kv-row" v-if="meta.comment"><dt>注释</dt><dd :title="meta.comment">{{ meta.comment }}</dd></div>
        </dl>
      </section>

      <!-- 字段 -->
      <section class="mb-4" v-if="meta.columns.length">
        <h4 class="ng-group-title">字段 ({{ meta.columns.length }})</h4>
        <div class="flex flex-col gap-0.5">
          <div v-for="c in meta.columns" :key="c.name" class="ng-col-row" :title="c.comment || c.name">
            <SvgIcon v-if="c.key === 'PRI'" name="key" size="10" class="text-warning shrink-0" />
            <span v-else class="w-2.5 shrink-0"></span>
            <span class="font-mono truncate" :class="c.key === 'PRI' ? 'text-primary font-semibold' : ''">{{ c.name }}</span>
            <span class="font-mono text-base-content/40 truncate ml-auto shrink-0">{{ c.type || '—' }}</span>
          </div>
        </div>
      </section>

      <!-- 索引 -->
      <section class="mb-4" v-if="meta.indexes.length">
        <h4 class="ng-group-title">索引 ({{ meta.indexes.length }})</h4>
        <div class="flex flex-col gap-1.5">
          <div v-for="i in meta.indexes" :key="i.name" class="ng-index-row">
            <div class="flex items-center gap-1.5">
              <span class="font-mono font-medium truncate">{{ i.name }}</span>
              <span v-if="i.unique" class="ng-tag">UNIQUE</span>
            </div>
            <div class="font-mono text-base-content/50 truncate" :title="i.columns">{{ i.columns }}</div>
          </div>
        </div>
      </section>

      <!-- 建表 SQL -->
      <section v-if="meta.createSql">
        <h4 class="ng-group-title">建表语句</h4>
        <div class="relative">
          <button class="ng-tb-btn absolute right-1 top-1 z-10" title="复制 SQL" @click="copySql">
            <SvgIcon name="copy" size="12" />
          </button>
          <pre class="ng-sql">{{ meta.createSql }}</pre>
        </div>
      </section>
    </div>

    <div v-else class="flex-1 flex items-center justify-center py-10 text-base-content/40 text-xs">无法读取表信息</div>
  </div>
</template>

<script setup lang="ts">
import { computed, watch } from 'vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { useToast } from '../../composables/useToast'
import { useTableMeta, formatBytes, formatCount } from './composables/useTableMeta'

const props = defineProps<{
  connectionId: string
  dbName?: string
  tableName: string
  dbType: string
}>()

const toast = useToast()
const { meta, loading, load } = useTableMeta(
  () => props.connectionId,
  () => props.dbName,
  () => props.tableName,
  () => props.dbType,
)

const key = computed(() => `${props.connectionId}|${props.dbName || ''}|${props.tableName}|${props.dbType}`)
watch(key, (k, old) => { if (k !== old) {load()} }, { immediate: true })

function reload() { load() }
async function copySql() {
  if (!meta.value?.createSql) {return}
  try {
    await navigator.clipboard.writeText(meta.value.createSql)
    toast.success('SQL 已复制')
  } catch {
    toast.error('复制失败')
  }
}

defineExpose({ reload })
</script>

<style scoped>
/* 内容超出视口时，底部留一条渐隐提示，避免用户以为「索引」等内容不存在 */
.ng-scroll {
  scrollbar-width: thin;
}
.ng-scroll::-webkit-scrollbar { width: 8px; }
.ng-scroll::-webkit-scrollbar-thumb {
  background: color-mix(in oklab, var(--color-base-content) 20%, transparent);
  border-radius: 4px;
}
.ng-scroll::-webkit-scrollbar-thumb:hover {
  background: color-mix(in oklab, var(--color-base-content) 32%, transparent);
}

.ng-tb-btn {
  display: inline-flex; align-items: center; gap: 4px;
  height: 22px; padding: 0 5px; border: 0; border-radius: 5px;
  background: transparent; color: var(--color-base-content);
  opacity: 0.7; font-size: 11px; cursor: pointer;
  transition: background 0.12s, opacity 0.12s;
}
.ng-tb-btn:hover:not(:disabled) { background: color-mix(in oklab, var(--color-primary) 12%, transparent); opacity: 1; }
.ng-tb-btn:disabled { opacity: 0.3; cursor: not-allowed; }

.ng-group-title {
  margin: 0 0 6px; font-size: 10px; font-weight: 700;
  text-transform: uppercase; letter-spacing: 0.06em;
  color: color-mix(in oklab, var(--color-base-content) 55%, transparent);
}
.ng-kv { margin: 0; display: flex; flex-direction: column; gap: 1px; }
.ng-kv-row { display: flex; gap: 8px; align-items: baseline; padding: 2px 0; border-bottom: 1px dashed color-mix(in oklab, var(--color-base-content) 8%, transparent); }
.ng-kv-row:last-child { border-bottom: 0; }
.ng-kv-row dt { width: 64px; shrink: 0; color: color-mix(in oklab, var(--color-base-content) 55%, transparent); }
.ng-kv-row dd { margin: 0; flex: 1; min-width: 0; word-break: break-all; }

.ng-col-row {
  display: flex; align-items: center; gap: 5px;
  padding: 2px 4px; border-radius: 4px;
}
.ng-col-row:hover { background: var(--color-base-200); }

.ng-index-row {
  padding: 4px 6px; border-radius: 5px;
  background: var(--color-base-200); border: 1px solid color-mix(in oklab, var(--color-base-content) 8%, transparent);
}
.ng-tag {
  padding: 0 4px; border-radius: 3px; font-size: 9px; font-weight: 700;
  background: color-mix(in oklab, var(--color-primary) 15%, transparent); color: var(--color-primary);
}
.ng-sql {
  margin: 0; padding: 8px; border-radius: 6px;
  background: var(--color-base-200);
  border: 1px solid color-mix(in oklab, var(--color-base-content) 8%, transparent);
  font-family: ui-monospace, 'SF Mono', Menlo, monospace;
  font-size: 10px; line-height: 1.6;
  white-space: pre-wrap; word-break: break-all;
  max-height: 320px; overflow: auto;
  color: var(--color-base-content);
}
</style>
