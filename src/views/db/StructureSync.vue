<template>
  <!-- Navicat 风格「结构同步」向导：连接选择 → 对象选择 → 结果概览 → 部署脚本 → 执行 -->
  <div class="ng-wizard flex flex-col h-full w-full min-w-0 overflow-hidden bg-base-100 text-base-content">
    <!-- ===== 顶部标题栏：源 ⬌ 目标 ===== -->
    <header class="ng-header shrink-0">
      <div class="flex items-center justify-center gap-4 py-3">
        <!-- 源 -->
        <div class="flex flex-col items-center min-w-[150px] max-w-[220px]">
          <span class="text-[13px] font-semibold truncate max-w-full" :title="sourceConn?.name">{{ sourceConn?.name || '请选择源' }}</span>
          <span class="text-[11px] text-base-content/50 truncate max-w-full">{{ sourceDb || '—' }}</span>
        </div>
        <span class="ng-db-icon ng-db-icon-src" aria-hidden="true"></span>
        <SvgIcon name="arrowRight" size="20" class="text-base-content/35 shrink-0" />
        <span class="ng-db-icon ng-db-icon-tgt" aria-hidden="true"></span>
        <!-- 目标 -->
        <div class="flex flex-col items-center min-w-[150px] max-w-[220px]">
          <span class="text-[13px] font-semibold truncate max-w-full" :title="targetConn?.name">{{ targetConn?.name || '请选择目标' }}</span>
          <span class="text-[11px] text-base-content/50 truncate max-w-full">{{ targetDb || '—' }}</span>
        </div>
      </div>
      <!-- 步骤指示 -->
      <nav class="flex items-center justify-center gap-1 pb-2.5">
        <template v-for="(label, i) in stepLabels" :key="label">
          <button
            class="ng-step"
            :class="{ 'ng-step-active': step === i + 1, 'ng-step-done': step > i + 1 }"
            :disabled="i + 1 > maxReachableStep"
            @click="i + 1 <= maxReachableStep && (step = i + 1)">
            <span class="ng-step-num">{{ i + 1 }}</span>
            <span>{{ label }}</span>
          </button>
          <SvgIcon v-if="i < stepLabels.length - 1" name="chevronRight" size="12" class="text-base-content/25" />
        </template>
      </nav>
    </header>

    <!-- ===== 内容区 ===== -->
    <div class="flex-1 overflow-auto min-h-0">
      <!-- ---------- 步骤 1：连接与数据库 ---------- -->
      <div v-if="step === 1" class="p-4 grid grid-cols-1 md:grid-cols-2 gap-x-8 gap-y-4 max-w-[1100px] mx-auto">
        <section>
          <h4 class="ng-section-title">源</h4>
          <label class="ng-field">
            <span>连接</span>
            <select v-model="sourceId" class="ng-select" @change="onSourceChange">
              <option value="">选择源连接</option>
              <option v-for="conn in connections" :key="conn.id" :value="conn.id">{{ conn.name }} ({{ conn.type }})</option>
            </select>
          </label>
          <label class="ng-field">
            <span>数据库</span>
            <select v-model="sourceDb" class="ng-select" :disabled="!sourceId || loadingSourceDb" @change="loadSourceTables">
              <option value="">{{ loadingSourceDb ? '加载中...' : '选择数据库' }}</option>
              <option v-for="d in sourceDatabases" :key="d" :value="d">{{ d }}</option>
            </select>
          </label>
          <div class="ng-info-card">
            <h5>信息</h5>
            <dl>
              <div><dt>云名称</dt><dd>--</dd></div>
              <div><dt>项目</dt><dd>我的连接</dd></div>
              <div><dt>数据库类型</dt><dd>{{ sourceConn ? dbTypeLabel(sourceConn.type) : '--' }}</dd></div>
              <div><dt>名称</dt><dd>{{ sourceConn?.name || '--' }}</dd></div>
              <div><dt>主机</dt><dd>{{ sourceConn?.host || '--' }}</dd></div>
              <div><dt>端口</dt><dd>{{ sourceConn?.port ?? '--' }}</dd></div>
              <div><dt>服务器版本</dt><dd>{{ sourceVersion || '--' }}</dd></div>
            </dl>
          </div>
        </section>
        <section>
          <h4 class="ng-section-title">目标</h4>
          <label class="ng-field">
            <span>连接</span>
            <select v-model="targetId" class="ng-select" @change="onTargetChange">
              <option value="">选择目标连接</option>
              <option v-for="conn in connections" :key="conn.id" :value="conn.id">{{ conn.name }} ({{ conn.type }})</option>
            </select>
          </label>
          <label class="ng-field">
            <span>数据库</span>
            <select v-model="targetDb" class="ng-select" :disabled="!targetId || loadingTargetDb" @change="loadTargetTables">
              <option value="">{{ loadingTargetDb ? '加载中...' : '选择数据库' }}</option>
              <option v-for="d in targetDatabases" :key="d" :value="d">{{ d }}</option>
            </select>
          </label>
          <div class="ng-info-card">
            <h5>信息</h5>
            <dl>
              <div><dt>云名称</dt><dd>--</dd></div>
              <div><dt>项目</dt><dd>我的连接</dd></div>
              <div><dt>数据库类型</dt><dd>{{ targetConn ? dbTypeLabel(targetConn.type) : '--' }}</dd></div>
              <div><dt>名称</dt><dd>{{ targetConn?.name || '--' }}</dd></div>
              <div><dt>主机</dt><dd>{{ targetConn?.host || '--' }}</dd></div>
              <div><dt>端口</dt><dd>{{ targetConn?.port ?? '--' }}</dd></div>
              <div><dt>服务器版本</dt><dd>{{ targetVersion || '--' }}</dd></div>
            </dl>
          </div>
        </section>
      </div>

      <!-- ---------- 步骤 2：对象（表）选择 ---------- -->
      <div v-else-if="step === 2" class="p-4 max-w-[1100px] mx-auto">
        <div class="flex items-center gap-2 mb-2">
          <span class="text-xs font-semibold text-base-content/70">选择要同步的对象</span>
          <select v-model="objectScope" class="ng-select ng-select-sm" @change="onScopeChange">
            <option value="all">所有对象</option>
            <option value="common">仅共有表</option>
            <option value="sourceOnly">仅源端独有</option>
            <option value="custom">自定义选择</option>
          </select>
          <div class="flex-1"></div>
          <button class="ng-btn" @click="selectAllTables">全选</button>
          <button class="ng-btn" @click="selectNone">清空</button>
        </div>
        <div class="ng-list">
          <div v-for="t in allTableEntries" :key="t.name" class="ng-list-row">
            <label class="flex items-center gap-2 flex-1 min-w-0 cursor-pointer">
              <input type="checkbox" class="checkbox checkbox-xs" :value="t.name" v-model="selectedTables" />
              <span class="font-mono text-xs truncate" :title="t.name">{{ t.name }}</span>
            </label>
            <span class="ng-tag" :class="t.badgeClass">{{ t.badge }}</span>
          </div>
          <div v-if="!allTableEntries.length" class="p-6 text-center text-xs text-base-content/50 italic">未读取到任何对象</div>
        </div>
        <div class="mt-2 text-xs text-base-content/60">已选 {{ selectedTables.length }} 个对象</div>
      </div>

      <!-- ---------- 步骤 3：对比结果概览 ---------- -->
      <div v-else-if="step === 3" class="flex flex-col h-full">
        <div class="flex flex-col flex-1 overflow-hidden">
          <!-- 按操作分组 / 统计 -->
          <div class="flex items-center gap-2 px-3 py-2 border-b border-base-content/10 shrink-0">
            <select v-model="groupMode" class="ng-select ng-select-sm">
              <option value="action">按操作分组</option>
              <option value="table">按对象分组</option>
            </select>
            <div class="flex-1"></div>
            <span class="ng-stat ng-stat-mod">修改 {{ actionCounts.modify }}</span>
            <span class="ng-stat ng-stat-add">创建 {{ actionCounts.create }}</span>
            <span class="ng-stat ng-stat-del">删除 {{ actionCounts.drop }}</span>
            <span v-if="notExecutableCount" class="ng-stat ng-stat-eq" :title="'这些差异后端只输出注释，不生成可执行语句（防误删）'">需人工 {{ notExecutableCount }}</span>
          </div>

          <!-- 三栏：源对象 / 操作 / 目标对象 -->
          <div class="ng-grid-head shrink-0">
            <span>源对象</span>
            <span class="text-center">操作</span>
            <span>目标对象</span>
          </div>
          <div class="flex-1 overflow-auto min-h-0">
            <template v-for="g in groupedByAction" :key="g.key">
              <!-- 分组行 -->
              <div class="ng-group-row" @click="toggleGroup(g.key)">
                <span class="flex items-center gap-1.5 min-w-0">
                  <span class="text-[9px] text-base-content/50 w-2.5">{{ expandedGroups.has(g.key) ? '▼' : '▶' }}</span>
                  <input type="checkbox" class="checkbox checkbox-xs" :checked="isGroupFullySelected(g)" :indeterminate="isGroupPartial(g)" @click.stop @change="toggleGroupSelect(g)" />
                  <span class="ng-action-icon" :class="g.iconClass" v-html="g.icon"></span>
                  <span class="text-xs font-medium truncate">{{ g.label }} (已选择 {{ selectedInGroup(g) }} 个 (共 {{ g.items.length }} 个))</span>
                </span>
                <span class="text-center">
                  <span class="ng-action-icon" :class="g.iconClass" v-html="g.icon"></span>
                </span>
                <span></span>
              </div>
              <!-- 明细行 -->
              <template v-if="expandedGroups.has(g.key)">
                <div v-for="it in g.items" :key="it.key" class="ng-diff-row" @click="toggleItem(it)">
                  <span class="flex items-center gap-1.5 min-w-0">
                    <span class="w-2.5"></span>
                    <input type="checkbox" class="checkbox checkbox-xs" :checked="it.selected" :disabled="it.isNoOp" @click.stop @change="toggleItem(it)" />
                    <span class="font-mono text-[11.5px] truncate" :class="it.sourceLabel === '—' ? 'text-base-content/30' : ''" :title="it.sourceLabel">{{ it.sourceLabel }}</span>
                  </span>
                  <span class="text-center">
                    <span class="ng-action-icon" :class="it.iconClass" :title="it.actionLabel" v-html="it.icon"></span>
                  </span>
                  <span class="font-mono text-[11.5px] truncate" :class="it.targetLabel === '—' ? 'text-base-content/30' : 'text-base-content/60'" :title="it.targetLabel">
                    {{ it.targetLabel }}
                    <span v-if="it.isNoOp" class="ml-1 ng-tag-manual">需人工</span>
                  </span>
                </div>
              </template>
            </template>
            <div v-if="!allDiffItems.length" class="p-8 text-center text-xs text-base-content/50">
              <SvgIcon name="checkCircle" size="18" class="text-success mb-2" />
              <div>所选对象结构完全一致，无需同步</div>
            </div>
          </div>
        </div>

        <!-- 底部 DDL / 部署脚本 双栏 -->
        <div class="ng-bottom-split shrink-0">
          <div class="flex items-center gap-1 px-2 h-7 border-b border-base-content/10">
            <button class="ng-tab" :class="{ 'ng-tab-active': bottomTab === 'ddl' }" @click="bottomTab = 'ddl'">DDL 比较</button>
            <button class="ng-tab" :class="{ 'ng-tab-active': bottomTab === 'deploy' }" @click="bottomTab = 'deploy'">部署脚本</button>
          </div>
          <pre class="ng-code">{{ bottomTab === 'ddl' ? ddlPreview : deployScript }}</pre>
        </div>
      </div>

      <!-- ---------- 步骤 4：部署脚本（完整） ---------- -->
      <div v-else-if="step === 4" class="flex flex-col h-full p-4">
        <div class="flex items-center gap-2 mb-2 shrink-0">
          <span class="text-xs font-semibold text-base-content/70">部署脚本（{{ selectedSqlArray.length }} 条语句）</span>
          <div class="flex-1"></div>
          <button class="ng-btn ng-btn-text" @click="copyAllSql"><SvgIcon name="copy" size="12" /> 复制全部</button>
        </div>
        <div class="ng-code-wrap flex-1 min-h-0">
          <pre class="ng-code ng-code-full"><template v-for="(sql, i) in selectedSqlArray" :key="i"><span class="ng-ln">{{ i + 1 }}</span><code :class="sqlKindClass(sql)">{{ sql }}</code></template><span v-if="!selectedSqlArray.length" class="text-base-content/40">没有需要执行的语句</span></pre>
        </div>
      </div>

      <!-- ---------- 步骤 5：执行结果 ---------- -->
      <div v-else class="flex flex-col items-center justify-center gap-3 p-10">
        <template v-if="execResult">
          <SvgIcon v-if="execResult.success" name="checkCircle" size="40" class="text-success" />
          <SvgIcon v-else name="alertCircle" size="40" class="text-error" />
          <h3 class="m-0 text-base font-semibold">{{ execResult.success ? '同步完成' : '同步失败' }}</h3>
          <p class="m-0 text-xs text-base-content/60">已执行 {{ execResult.executed }} 条语句</p>
          <div v-if="execResult.errors.length" class="w-full max-w-[640px] max-h-[300px] overflow-auto p-3 rounded-lg bg-error/10 text-error text-[11px]">
            <div v-for="(err, i) in execResult.errors" :key="i" class="py-1 border-b border-error/20 last:border-0 font-mono">{{ err }}</div>
          </div>
        </template>
        <div v-else class="flex flex-col items-center gap-3">
          <span class="loading loading-spinner loading-md"></span>
          <span class="text-xs text-base-content/60">正在执行同步...</span>
        </div>
      </div>
    </div>

    <!-- ===== 底部操作栏 ===== -->
    <footer class="ng-footer shrink-0">
      <div class="flex items-center gap-1.5">
        <div class="relative">
          <button class="ng-btn ng-btn-text" @click="profileMenuOpen = !profileMenuOpen">
            保存配置文件 <SvgIcon name="chevronDown" size="11" />
          </button>
          <div v-if="profileMenuOpen" class="absolute bottom-full left-0 mb-1 z-50 min-w-[160px] bg-base-100 border border-base-content/10 rounded-lg shadow-lg py-1" @click.stop>
            <button class="ng-menu-item" @click="saveProfile">保存当前配置</button>
            <button class="ng-menu-item" @click="loadProfile">加载已保存配置</button>
          </div>
        </div>
        <button class="ng-btn ng-btn-text" @click="loadProfile">加载配置文件</button>
        <button class="ng-btn ng-btn-text" @click="showOptions = !showOptions">选项</button>
      </div>
      <div class="flex items-center gap-1.5">
        <template v-if="step === 1">
          <button class="ng-btn ng-btn-primary" :disabled="!canGoStep2" @click="goStep2">比较</button>
        </template>
        <template v-else-if="step === 2">
          <button class="ng-btn" @click="step = 1">上一步</button>
          <button class="ng-btn ng-btn-primary" :disabled="!selectedTables.length || comparing" @click="startCompare">
            {{ comparing ? '正在比较...' : '比较' }}
          </button>
        </template>
        <template v-else-if="step === 3">
          <button class="ng-btn" @click="step = 2">上一步</button>
          <button class="ng-btn" :disabled="comparing" @click="recompare">重新比较</button>
          <button class="ng-btn ng-btn-primary" :disabled="!selectedSqlArray.length" @click="step = 4">下一步</button>
        </template>
        <template v-else-if="step === 4">
          <button class="ng-btn" @click="step = 3">上一步</button>
          <button class="ng-btn" :disabled="comparing" @click="recompare">重新比较</button>
          <button class="ng-btn ng-btn-primary" :disabled="!selectedSqlArray.length || executing" @click="executeSync">
            {{ executing ? '执行中...' : '开始' }}
          </button>
        </template>
        <template v-else>
          <button class="ng-btn ng-btn-primary" @click="close">完成</button>
        </template>
      </div>
    </footer>

    <!-- 对比进度浮层（Navicat「正在比较数据库...」） -->
    <Teleport to="body">
      <div v-if="comparing" class="fixed inset-0 z-[2000] flex items-center justify-center bg-black/30">
        <div class="w-[420px] max-w-[90vw] rounded-xl bg-base-100 p-5 shadow-2xl">
          <div class="flex items-center gap-2.5 mb-3">
            <span class="loading loading-spinner loading-sm text-primary"></span>
            <span class="text-sm font-semibold">正在比较数据库...</span>
          </div>
          <div class="text-xs text-base-content/60 mb-2">表 {{ compareProgress }} / {{ Math.max(compareTotal, 1) }}</div>
          <div class="h-1.5 rounded-full bg-base-200 overflow-hidden">
            <div class="h-full bg-primary transition-all duration-200" :style="{ width: progressPct + '%' }"></div>
          </div>
        </div>
      </div>
      <!-- 已保存配置浮层 -->
      <div v-if="showProfiles" class="fixed inset-0 z-[2000] flex items-center justify-center bg-black/30" @click="showProfiles = false">
        <div class="w-[440px] max-w-[90vw] max-h-[70vh] flex flex-col rounded-xl bg-base-100 shadow-2xl" @click.stop>
          <div class="px-4 py-3 border-b border-base-content/10 text-sm font-semibold">加载配置文件</div>
          <div class="p-3 overflow-auto flex-1">
            <div v-for="(p, i) in profiles" :key="i" class="flex items-center gap-2 p-2 rounded-lg hover:bg-base-200">
              <span class="flex-1 min-w-0 text-xs truncate">{{ p.name }}</span>
              <button class="ng-btn ng-btn-text" @click="applyProfile(p)">加载</button>
              <button class="ng-btn ng-btn-text text-error" @click="deleteProfile(i)">删除</button>
            </div>
            <div v-if="!profiles.length" class="p-6 text-center text-xs text-base-content/50">暂无已保存的配置</div>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- 选项抽屉 -->
    <Teleport to="body">
      <div v-if="showOptions" class="fixed inset-0 z-[2000] flex items-center justify-center bg-black/30" @click="showOptions = false">
        <div class="w-[420px] max-w-[90vw] rounded-xl bg-base-100 p-4 shadow-2xl" @click.stop>
          <h4 class="m-0 mb-3 text-sm font-semibold">选项</h4>
          <label class="flex items-center gap-2 py-1.5 text-xs cursor-pointer">
            <input type="checkbox" class="checkbox checkbox-xs" v-model="options.autoInc" />
            <span>同步 AUTO_INCREMENT 值</span>
          </label>
          <label class="flex items-center gap-2 py-1.5 text-xs cursor-pointer">
            <input type="checkbox" class="checkbox checkbox-xs" v-model="options.foreignKeyCheck" />
            <span>脚本首尾添加 SET FOREIGN_KEY_CHECKS 开关</span>
          </label>
          <label class="flex items-center gap-2 py-1.5 text-xs cursor-pointer">
            <input type="checkbox" class="checkbox checkbox-xs" v-model="options.selectAllByDefault" />
            <span>对比完成后默认全选差异项</span>
          </label>
          <div class="flex justify-end mt-3">
            <button class="ng-btn ng-btn-primary" @click="showOptions = false">确定</button>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>

<script setup lang="ts">
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { ref, computed, watch, nextTick, onMounted, onUnmounted } from 'vue'
import { getTauriAPI } from '../../utils/tauri-api'
import { useDBManager } from '../../composables/useDBManager'
import { useToast } from '../../composables/useToast'

const props = defineProps<{ embedded?: boolean }>()
const emit = defineEmits<{ close: [] }>()

const db = useDBManager()
const toast = useToast()
const connections = computed(() => db.connections.value)

// ============ 向导步骤 ============
const stepLabels = ['连接', '对象选择', '结果', '部署脚本', '执行']
const step = ref(1)
const maxReachableStep = computed(() => {
  if (result.value) {return 5}
  if (selectedTables.value.length && sourceId.value && targetId.value) {return comparing.value ? 3 : 2}
  if (sourceId.value && targetId.value) {return 2}
  return 1
})

// ============ 连接与库 ============
const sourceId = ref('')
const targetId = ref('')
const sourceDb = ref('')
const targetDb = ref('')
const sourceDatabases = ref<string[]>([])
const targetDatabases = ref<string[]>([])
const loadingSourceDb = ref(false)
const loadingTargetDb = ref(false)
const sourceVersion = ref('')
const targetVersion = ref('')

const sourceConn = computed(() => connections.value.find(c => c.id === sourceId.value) || null)
const targetConn = computed(() => connections.value.find(c => c.id === targetId.value) || null)

function dbTypeLabel(t: string): string {
  const map: Record<string, string> = { mysql: 'MySQL', postgresql: 'PostgreSQL', sqlite: 'SQLite', redis: 'Redis', elasticsearch: 'Elasticsearch' }
  return map[t] || t
}

async function fetchVersion(connId: string): Promise<string> {
  const conn = connections.value.find(c => c.id === connId)
  if (!conn) {return ''}
  const sql = conn.type === 'mysql' ? 'SELECT VERSION() AS v'
    : conn.type === 'postgresql' ? 'SELECT version() AS v'
    : 'SELECT sqlite_version() AS v'
  try {
    const res: any = await getTauriAPI().dbQuery(connId, sql)
    const rows = res?.rows ?? (Array.isArray(res) ? res : [])
    const v = rows?.[0]?.v ?? rows?.[0]?.V
    return v ? String(v) : ''
  } catch {
    return ''
  }
}

async function onSourceChange() {
  sourceDatabases.value = []
  sourceDb.value = ''
  sourceTables.value = []
  sourceVersion.value = ''
  if (!sourceId.value) {return}
  loadingSourceDb.value = true
  try {
    const conn = sourceConn.value
    if (conn) {await getTauriAPI().dbConnect(JSON.parse(JSON.stringify(conn)))}
    const res = await getTauriAPI().dbGetDatabases(sourceId.value)
    if (res?.success) {sourceDatabases.value = res.databases || []}
    else if (res?.error) {toast.error('获取源数据库列表失败: ' + res.error)}
    sourceVersion.value = await fetchVersion(sourceId.value)
  } catch (e: unknown) {
    toast.error('获取源数据库列表失败: ' + (e instanceof Error ? e.message : String(e)))
  } finally {
    loadingSourceDb.value = false
  }
}

async function onTargetChange() {
  targetDatabases.value = []
  targetDb.value = ''
  targetTables.value = []
  targetVersion.value = ''
  if (!targetId.value) {return}
  loadingTargetDb.value = true
  try {
    const conn = targetConn.value
    if (conn) {await getTauriAPI().dbConnect(JSON.parse(JSON.stringify(conn)))}
    const res = await getTauriAPI().dbGetDatabases(targetId.value)
    if (res?.success) {targetDatabases.value = res.databases || []}
    else if (res?.error) {toast.error('获取目标数据库列表失败: ' + res.error)}
    targetVersion.value = await fetchVersion(targetId.value)
  } catch (e: unknown) {
    toast.error('获取目标数据库列表失败: ' + (e instanceof Error ? e.message : String(e)))
  } finally {
    loadingTargetDb.value = false
  }
}

// ============ 表清单 ============
const sourceTables = ref<string[]>([])
const targetTables = ref<string[]>([])
const selectedTables = ref<string[]>([])
const objectScope = ref<'all' | 'common' | 'sourceOnly' | 'custom'>('common')

async function loadSourceTables() {
  if (!sourceId.value || !sourceDb.value) {return}
  try {
    const res = await getTauriAPI().dbGetTables(sourceId.value, sourceDb.value)
    if (res?.success) {sourceTables.value = (res as any).tables || []}
  } catch { /* ignore */ }
}
async function loadTargetTables() {
  if (!targetId.value || !targetDb.value) {return}
  try {
    const res = await getTauriAPI().dbGetTables(targetId.value, targetDb.value)
    if (res?.success) {targetTables.value = (res as any).tables || []}
  } catch { /* ignore */ }
}

const commonTablesList = computed(() => {
  const t = new Set(targetTables.value.map(x => x.toLowerCase()))
  return sourceTables.value.filter(x => t.has(x.toLowerCase()))
})
const sourceOnlyTables = computed(() => {
  const t = new Set(targetTables.value.map(x => x.toLowerCase()))
  return sourceTables.value.filter(x => !t.has(x.toLowerCase()))
})
const targetOnlyTables = computed(() => {
  const s = new Set(sourceTables.value.map(x => x.toLowerCase()))
  return targetTables.value.filter(x => !s.has(x.toLowerCase()))
})

const allTableEntries = computed(() => {
  const out: { name: string; badge: string; badgeClass: string }[] = []
  for (const n of sourceOnlyTables.value) {out.push({ name: n, badge: '仅源', badgeClass: 'ng-tag-src' })}
  for (const n of targetOnlyTables.value) {out.push({ name: n, badge: '仅目标', badgeClass: 'ng-tag-tgt' })}
  for (const n of commonTablesList.value) {out.push({ name: n, badge: '共有', badgeClass: 'ng-tag-common' })}
  return out
})

function onScopeChange() {
  if (objectScope.value === 'all') {selectAllTables()}
  else if (objectScope.value === 'common') {selectedTables.value = [...commonTablesList.value]}
  else if (objectScope.value === 'sourceOnly') {selectedTables.value = [...sourceOnlyTables.value]}
  else {selectedTables.value = []}
}
function selectAllTables() { selectedTables.value = allTableEntries.value.map(t => t.name) }
function selectNone() { selectedTables.value = []; objectScope.value = 'custom' }

const canGoStep2 = computed(() => !!(sourceId.value && targetId.value && sourceDb.value && targetDb.value))

function goStep2() {
  step.value = 2
  if (sourceTables.value.length === 0) {void loadSourceTables()}
  if (targetTables.value.length === 0) {void loadTargetTables()}
  // 默认仅共有表（Navicat 默认行为）
  if (!selectedTables.value.length) {
    selectedTables.value = commonTablesList.value.length
      ? [...commonTablesList.value]
      : allTableEntries.value.map(t => t.name)
  }
}

// ============ 对比 ============
interface StructureDiffItem {
  tableName: string
  diffType: string
  sourceValue?: any
  targetValue?: any
  sql: string
  selected?: boolean
}
interface StructureSyncResult {
  success?: boolean
  diffs: StructureDiffItem[]
  sourceTables: string[]
  targetTables: string[]
  commonTables: string[]
}

const result = ref<StructureSyncResult | null>(null)
const comparing = ref(false)
const compareProgress = ref(0)
const compareTotal = ref(0)
const executing = ref(false)
const execResult = ref<{ success: boolean; executed: number; errors: string[] } | null>(null)
const progressPct = computed(() => {
  if (!compareTotal.value) {return comparing.value ? 30 : 0}
  return Math.min(100, Math.round((compareProgress.value / compareTotal.value) * 100))
})

let unlistenProgress: (() => void) | null = null
onUnmounted(() => { if (unlistenProgress) {unlistenProgress()} })

// 独立挂载（Web 直达 / 刷新页面）时连接列表可能尚未加载，主动拉一次
onMounted(() => { void db.loadConnections() })

async function startCompare() {
  comparing.value = true
  result.value = null
  execResult.value = null
  compareProgress.value = 0
  compareTotal.value = selectedTables.value.length
  step.value = 3
  try {
    const { listen } = await import('@tauri-apps/api/event')
    unlistenProgress = await listen<{ current: number; total: number }>('db:compare-progress', (e) => {
      compareProgress.value = e.payload.current
      if (e.payload.total) {compareTotal.value = e.payload.total}
    })
  } catch { /* web 端无 Tauri 事件，忽略 */ }

  try {
    const res: any = await getTauriAPI().dbCompareStructures(sourceId.value, sourceDb.value, targetId.value, targetDb.value)
    let diffs: StructureDiffItem[] = []
    if (res?.success && Array.isArray(res.diffs)) {diffs = res.diffs}
    const selectedSet = new Set(selectedTables.value)
    result.value = {
      success: true,
      diffs: diffs.filter(d => selectedSet.has(d.tableName)),
      sourceTables: sourceTables.value,
      targetTables: targetTables.value,
      commonTables: commonTablesList.value,
    }
    // 默认全选可执行项（清空取消集合）；关闭该选项则全部不选
    deselectedKeys.value = new Set()
    if (!options.value.selectAllByDefault) {
      // allDiffItems 依赖 result，需等一轮渲染后才拿得到新派生结果
      await nextTick()
      const all = new Set<string>()
      for (const it of allDiffItems.value) {if (!it.isNoOp) {all.add(it.key)}}
      deselectedKeys.value = all
    }
    expandedGroups.value = new Set(['modify', 'create', 'drop', 'noop'])
  } catch (e: any) {
    toast.error('对比失败: ' + (e?.message || '未知错误'))
    step.value = 2
  } finally {
    comparing.value = false
    compareProgress.value = selectedTables.value.length
    if (unlistenProgress) {unlistenProgress(); unlistenProgress = null}
  }
}
function recompare() { void startCompare() }

// ============ 差异项 → 操作分类 ============
type ActionKind = 'modify' | 'create' | 'drop' | 'noop'

/** diffType → Navicat 三种操作：创建(+) / 修改(→) / 删除(×) / 无操作(=) */
function actionOf(diffType: string): ActionKind {
  switch (diffType) {
    case 'table_only_in_source': return 'create'
    case 'column_added':
    case 'index_added':
    case 'column_modified':
    case 'index_modified':
    case 'primary_key_changed': return 'modify'
    case 'table_only_in_target':
    case 'column_removed':
    case 'index_removed': return 'drop'
    default: return 'noop'
  }
}

const ACTION_META: Record<ActionKind, { label: string; icon: string; iconClass: string }> = {
  modify: {
    label: '要修改的对象', iconClass: 'ng-ic-mod',
    icon: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><line x1="5" y1="12" x2="19" y2="12"/><polyline points="12 5 19 12 12 19"/></svg>',
  },
  create: {
    label: '要创建的对象', iconClass: 'ng-ic-add',
    icon: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>',
  },
  drop: {
    label: '要删除的对象', iconClass: 'ng-ic-del',
    icon: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><line x1="6" y1="6" x2="18" y2="18"/><line x1="18" y1="6" x2="6" y2="18"/></svg>',
  },
  noop: {
    label: '无操作', iconClass: 'ng-ic-eq',
    icon: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="5" y1="10" x2="19" y2="10"/><line x1="5" y1="14" x2="19" y2="14"/></svg>',
  },
}

/**
 * 判断 sql 是否为「不可执行」的注释。
 * 后端对 table_only_in_target / column_removed / index_removed / primary_key_changed
 * 只写注释不生成 DROP 语句（安全考虑，防误删），这类差异仍需在分组里展示，
 * 但复选框禁用、标为「不生成语句」。所以「是否无操作」与「归哪个分组」是两件事，
 * 分组一律按 diffType 判定（见 actionOf）。
 */
function isNoOpSql(sql: string): boolean {
  const s = (sql || '').trim()
  return !s || s.startsWith('--')
}

interface DiffItem {
  key: string
  tableName: string
  diffType: string
  action: ActionKind
  sourceLabel: string
  targetLabel: string
  sql: string
  selected: boolean
  /** 不可执行（sql 是注释）：复选框禁用 */
  isNoOp: boolean
  icon: string
  iconClass: string
  actionLabel: string
}

/**
 * 选中态独立存储：`allDiffItems` 是从 result 派生的计算属性，每次重算都会生成新对象，
 * 直接改派生对象的对象字段不会持久化也不触发视图更新（曾导致「取消分组选中后计数不变」）。
 * 语义：默认可执行项全部选中，用户取消的 key 记入 deselectedKeys。
 */
const deselectedKeys = ref<Set<string>>(new Set())

const allDiffItems = computed<DiffItem[]>(() => {
  if (!result.value) {return []}
  return result.value.diffs.map((d, i) => {
    // 分组按 diffType 判定（展示语义）；是否可执行按 sql 判定（执行语义）
    const action = actionOf(d.diffType)
    const executable = action !== 'noop' && !isNoOpSql(d.sql)
    const meta = ACTION_META[action]
    const key = `${d.tableName}-${d.diffType}-${i}`
    const selected = executable && !deselectedKeys.value.has(key)
    const src = getCompactValue(d.sourceValue)
    const tgt = getCompactValue(d.targetValue)
    // 对象级差异（整表）直接显示表名；字段/索引级差异补表名前缀，避免「只知道字段名不知属于哪张表」。
    // '—' 表示该侧不存在该对象，原样保留作为明确的「无」占位。
    const isTableLevel = d.diffType === 'table_only_in_source' || d.diffType === 'table_only_in_target'
    const withTable = (v: string) => (isTableLevel || v === '—' ? v : `${d.tableName} · ${v}`)
    return {
      key,
      tableName: d.tableName,
      diffType: d.diffType,
      action,
      sourceLabel: withTable(src),
      targetLabel: withTable(tgt),
      sql: d.sql,
      selected,
      isNoOp: !executable,
      icon: meta.icon,
      iconClass: meta.iconClass,
      actionLabel: executable ? meta.label : `${meta.label}（不生成语句）`,
    }
  })
})

/** 不生成可执行语句的差异数（后端只写注释，需人工处理） */
const notExecutableCount = computed(() => allDiffItems.value.filter(i => i.isNoOp).length)
const actionCounts = computed(() => {
  const c = { modify: 0, modifySelected: 0, create: 0, drop: 0 }
  for (const it of allDiffItems.value) {
    if (it.action === 'modify') {c.modify++}
    else if (it.action === 'create') {c.create++}
    else if (it.action === 'drop') {c.drop++}
  }
  return c
})

// 已选中的可执行 SQL
const selectedSqlArray = computed(() =>
  allDiffItems.value.filter(i => i.selected && !i.isNoOp).map(i => i.sql)
)
const selectedCount = computed(() => selectedSqlArray.value.length)

function toggleItem(it: DiffItem) {
  if (it.isNoOp) {return}
  const next = new Set(deselectedKeys.value)
  if (next.has(it.key)) {next.delete(it.key)} else {next.add(it.key)}
  deselectedKeys.value = next
}
function isItemSelected(it: DiffItem) { return it.selected }

// ============ 分组 ============
const groupMode = ref<'action' | 'table'>('action')
const expandedGroups = ref<Set<string>>(new Set(['modify', 'create', 'drop']))

function toggleGroup(key: string) {
  const s = new Set(expandedGroups.value)
  if (s.has(key)) {s.delete(key)} else {s.add(key)}
  expandedGroups.value = s
}

interface DiffGroup {
  key: string
  label: string
  icon: string
  iconClass: string
  items: DiffItem[]
}

const groupedByAction = computed<DiffGroup[]>(() => {
  if (groupMode.value === 'table') {
    const map = new Map<string, DiffItem[]>()
    for (const it of allDiffItems.value) {
      if (!map.has(it.tableName)) {map.set(it.tableName, [])}
      map.get(it.tableName)!.push(it)
    }
    return [...map.entries()].map(([tableName, items]) => {
      const meta = ACTION_META[items[0]?.action ?? 'noop']
      return { key: `t-${tableName}`, label: tableName, icon: meta.icon, iconClass: meta.iconClass, items }
    })
  }
  const order: ActionKind[] = ['modify', 'create', 'drop']
  return order
    .map(k => ({ k, items: allDiffItems.value.filter(i => i.action === k) }))
    .filter(g => g.items.length > 0)
    .map(g => ({
      key: g.k,
      label: ACTION_META[g.k].label,
      icon: ACTION_META[g.k].icon,
      iconClass: ACTION_META[g.k].iconClass,
      items: g.items,
    }))
})

function selectedInGroup(g: DiffGroup): number { return g.items.filter(i => i.selected).length }
function isGroupFullySelected(g: DiffGroup): boolean {
  const selectable = g.items.filter(i => !i.isNoOp)
  return selectable.length > 0 && selectable.every(i => i.selected)
}
function isGroupPartial(g: DiffGroup): boolean {
  const selectable = g.items.filter(i => !i.isNoOp)
  const n = selectable.filter(i => i.selected).length
  return n > 0 && n < selectable.length
}
function toggleGroupSelect(g: DiffGroup) {
  const target = !isGroupFullySelected(g)
  const next = new Set(deselectedKeys.value)
  for (const it of g.items) {
    if (it.isNoOp) {continue}
    if (target) {next.delete(it.key)} else {next.add(it.key)}
  }
  deselectedKeys.value = next
}

// ============ 底部预览 ============
const bottomTab = ref<'ddl' | 'deploy'>('deploy')
const ddlPreview = computed(() => {
  const lines: string[] = []
  for (const it of allDiffItems.value) {
    if (it.isNoOp) {continue}
    lines.push(`-- ${it.tableName}: ${it.actionLabel}`)
    lines.push(`--   源: ${it.sourceLabel}`)
    lines.push(`--   目标: ${it.targetLabel}`)
    lines.push(it.sql)
    lines.push('')
  }
  return lines.join('\n') || '-- 无差异'
})
const deployScript = computed(() => buildFullScript(selectedSqlArray.value))

function buildFullScript(sqls: string[]): string {
  if (!sqls.length) {return '-- 没有需要执行的语句'}
  const parts: string[] = []
  if (options.value.foreignKeyCheck) {parts.push('SET FOREIGN_KEY_CHECKS=0;', '')}
  for (const s of sqls) {parts.push(s.trim(), '')}
  if (options.value.foreignKeyCheck) {parts.push('SET FOREIGN_KEY_CHECKS=1;')}
  return parts.join('\n')
}

function sqlKindClass(sql: string): string {
  const s = sql.trim().toUpperCase()
  if (s.startsWith('--')) {return 'ng-sql-comment'}
  if (s.startsWith('ALTER')) {return 'ng-sql-alter'}
  if (s.startsWith('CREATE')) {return 'ng-sql-create'}
  if (s.startsWith('DROP')) {return 'ng-sql-drop'}
  return ''
}

// ============ 执行 ============
async function executeSync() {
  step.value = 5
  executing.value = true
  try {
    const sqls = selectedSqlArray.value
    const payload = options.value.foreignKeyCheck ? buildFullScript(sqls).split('\n').filter(l => l.trim()) : sqls
    const res: any = await getTauriAPI().dbExecuteStructureSync(targetId.value, payload, targetDb.value)
    execResult.value = res
      ? { success: !!res.success, executed: res.executed ?? sqls.length, errors: res.errors ?? [] }
      : { success: false, executed: 0, errors: ['后端未返回执行结果'] }
  } catch (e: any) {
    execResult.value = { success: false, executed: 0, errors: [e?.message || '执行失败'] }
  } finally {
    executing.value = false
  }
}

function close() {
  reset()
  emit('close')
}

async function copyAllSql() {
  const sqls = selectedSqlArray.value
  if (!sqls.length) {toast.warning('没有可复制的语句'); return}
  try {
    await navigator.clipboard.writeText(buildFullScript(sqls))
    toast.success(`已复制 ${sqls.length} 条语句`)
  } catch {
    toast.error('复制失败')
  }
}
function reset() {
  step.value = 1
  result.value = null
  execResult.value = null
  selectedTables.value = []
  deselectedKeys.value = new Set()
  expandedGroups.value = new Set(['modify', 'create', 'drop'])
  compareProgress.value = 0
}

// ============ 配置文件 / 选项 ============
const options = ref({ autoInc: true, foreignKeyCheck: true, selectAllByDefault: true })
const showOptions = ref(false)
const profileMenuOpen = ref(false)
const showProfiles = ref(false)

interface SyncProfile {
  name: string
  sourceId: string; targetId: string; sourceDb: string; targetDb: string
}
const profiles = ref<SyncProfile[]>([])
const PROFILE_KEY = 'db_structure_sync_profiles'

async function loadProfiles() {
  try {
    const raw = await getTauriAPI().getSetting(PROFILE_KEY)
    profiles.value = raw ? JSON.parse(raw) : []
  } catch { profiles.value = [] }
}
async function persistProfiles() {
  try { await getTauriAPI().setSetting(PROFILE_KEY, JSON.stringify(profiles.value)) } catch { /* ignore */ }
}
async function saveProfile() {
  profileMenuOpen.value = false
  if (!canGoStep2.value) {toast.warning('请先选择源与目标的连接和数据库'); return}
  const name = `${sourceConn.value?.name}/${sourceDb.value} → ${targetConn.value?.name}/${targetDb.value}`
  profiles.value.push({ name, sourceId: sourceId.value, targetId: targetId.value, sourceDb: sourceDb.value, targetDb: targetDb.value })
  await persistProfiles()
  toast.success('配置已保存')
}
async function loadProfile() {
  profileMenuOpen.value = false
  await loadProfiles()
  showProfiles.value = true
}
async function applyProfile(p: SyncProfile) {
  showProfiles.value = false
  sourceId.value = p.sourceId
  targetId.value = p.targetId
  await onSourceChange()
  await onTargetChange()
  sourceDb.value = p.sourceDb
  targetDb.value = p.targetDb
  await loadSourceTables()
  await loadTargetTables()
  toast.success('配置已加载')
}
async function deleteProfile(i: number) {
  profiles.value.splice(i, 1)
  await persistProfiles()
}
void loadProfiles()

// ============ 值展示（紧凑） ============
function getCompactValue(value: any): string {
  if (value == null) {return '—'}
  if (typeof value === 'string') {return value}
  if (typeof value === 'object') {
    const parts: string[] = []
    const colName = value.name || value.COLUMN_NAME || value.indexName || value.KEY_NAME
    const colType = value.type || value.COLUMN_TYPE
    const nullable = value.nullable !== undefined ? value.nullable : (value.IS_NULLABLE === 'YES')
    const defaultVal = value.default !== undefined ? value.default : value.COLUMN_DEFAULT
    const comment = value.comment || value.COLUMN_COMMENT
    if (colName) {parts.push(colName)}
    if (colType) {parts.push(colType)}
    if (value.nullable !== undefined && !nullable) {parts.push('NOT NULL')}
    if (defaultVal != null) {parts.push(`DEFAULT ${defaultVal}`)}
    if (comment) {parts.push(`COMMENT '${comment}'`)}
    if (parts.length) {return parts.join(' ')}
    const json = JSON.stringify(value)
    return json.length > 80 ? json.slice(0, 80) + '…' : json
  }
  return String(value)
}

watch(selectedTables, () => {
  if (result.value) {result.value = null}
})
</script>

<style scoped>
/* ===== 顶部 ===== */
.ng-header {
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
  background: var(--color-base-200);
}
.ng-db-icon {
  width: 18px; height: 22px; border-radius: 3px; flex-shrink: 0;
  box-shadow: inset 0 0 0 1px rgba(0,0,0,0.12);
}
.ng-db-icon-src { background: linear-gradient(160deg, #67c23a, #3f9e1f); }
.ng-db-icon-tgt { background: linear-gradient(160deg, #6bb7e8, #3d8ec9); }

.ng-step {
  display: inline-flex; align-items: center; gap: 5px;
  padding: 2px 9px; border: 0; border-radius: 999px;
  background: transparent; color: color-mix(in oklab, var(--color-base-content) 55%, transparent);
  font-size: 11px; cursor: pointer;
}
.ng-step:disabled { cursor: default; }
.ng-step-num {
  display: inline-flex; align-items: center; justify-content: center;
  width: 15px; height: 15px; border-radius: 999px;
  background: color-mix(in oklab, var(--color-base-content) 12%, transparent);
  font-size: 9px; font-weight: 700;
}
.ng-step-active { color: var(--color-primary); background: color-mix(in oklab, var(--color-primary) 12%, transparent); }
.ng-step-active .ng-step-num { background: var(--color-primary); color: var(--color-primary-content); }
.ng-step-done { color: var(--color-base-content); }

/* ===== 表单 ===== */
.ng-section-title { margin: 0 0 8px; font-size: 12px; font-weight: 700; color: var(--color-primary); }
.ng-field { display: flex; flex-direction: column; gap: 3px; margin-bottom: 10px; }
.ng-field > span { font-size: 11px; color: color-mix(in oklab, var(--color-base-content) 60%, transparent); }
.ng-select {
  width: 100%; height: 28px; padding: 0 8px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 5px; background: var(--color-base-100); color: var(--color-base-content);
  font-size: 12px;
}
.ng-select:disabled { opacity: 0.5; }
.ng-select-sm { width: auto; height: 24px; font-size: 11px; }

.ng-info-card {
  margin-top: 14px; padding: 10px 12px; border-radius: 6px;
  background: var(--color-base-200);
  border: 1px solid color-mix(in oklab, var(--color-base-content) 8%, transparent);
}
.ng-info-card h5 { margin: 0 0 6px; font-size: 11px; font-weight: 700; color: var(--color-primary); }
.ng-info-card dl { margin: 0; display: flex; flex-direction: column; gap: 2px; }
.ng-info-card dl > div { display: flex; gap: 6px; font-size: 11px; line-height: 1.6; }
.ng-info-card dt { width: 68px; flex-shrink: 0; color: color-mix(in oklab, var(--color-base-content) 50%, transparent); }
.ng-info-card dd { margin: 0; flex: 1; min-width: 0; word-break: break-all; }

/* ===== 列表 ===== */
.ng-list {
  max-height: 420px; overflow-y: auto;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
  border-radius: 6px; background: var(--color-base-100);
}
.ng-list-row {
  display: flex; align-items: center; gap: 8px;
  padding: 3px 10px; border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 6%, transparent);
}
.ng-list-row:last-child { border-bottom: 0; }
.ng-list-row:hover { background: var(--color-base-200); }

.ng-tag { padding: 0 6px; border-radius: 3px; font-size: 10px; font-weight: 600; flex-shrink: 0; }
.ng-tag-src { background: color-mix(in oklab, #3b82f6 15%, transparent); color: #2563eb; }
.ng-tag-tgt { background: color-mix(in oklab, #a855f7 15%, transparent); color: #9333ea; }
.ng-tag-common { background: color-mix(in oklab, #22c55e 15%, transparent); color: #16a34a; }

/* ===== 差异表格 ===== */
.ng-grid-head {
  display: grid; grid-template-columns: 1fr 80px 1fr;
  padding: 4px 10px; font-size: 11px; font-weight: 600;
  color: color-mix(in oklab, var(--color-base-content) 60%, transparent);
  background: var(--color-base-200);
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
}
.ng-group-row {
  display: grid; grid-template-columns: 1fr 80px 1fr;
  align-items: center; padding: 3px 10px; cursor: pointer;
  background: color-mix(in oklab, var(--color-base-content) 3%, var(--color-base-100));
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 6%, transparent);
}
.ng-group-row:hover { background: var(--color-base-200); }
.ng-diff-row {
  display: grid; grid-template-columns: 1fr 80px 1fr;
  align-items: center; padding: 2px 10px; cursor: pointer;
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 4%, transparent);
}
.ng-diff-row:hover { background: color-mix(in oklab, var(--color-primary) 6%, transparent); }
.ng-group-row > :first-child,
.ng-group-row > :last-child,
.ng-diff-row > :first-child,
.ng-diff-row > :last-child { min-width: 0; }

.ng-action-icon { display: inline-flex; align-items: center; justify-content: center; }
/* 中间「操作」列统一居中（源/目标对象列左对齐） */
.ng-grid-head > :nth-child(2),
.ng-group-row > :nth-child(2),
.ng-diff-row > :nth-child(2) {
  display: flex; align-items: center; justify-content: center;
}
.ng-ic-mod { color: #3b82f6; }
.ng-ic-add { color: #22c55e; }
.ng-ic-del { color: #ef4444; }
.ng-ic-eq { color: color-mix(in oklab, var(--color-base-content) 40%, transparent); }

.ng-stat { padding: 1px 8px; border-radius: 999px; font-size: 10.5px; font-weight: 600; }
.ng-stat-mod { background: color-mix(in oklab, #3b82f6 14%, transparent); color: #2563eb; }
.ng-stat-add { background: color-mix(in oklab, #22c55e 14%, transparent); color: #16a34a; }
.ng-stat-del { background: color-mix(in oklab, #ef4444 14%, transparent); color: #dc2626; }
.ng-stat-eq { background: color-mix(in oklab, var(--color-base-content) 10%, transparent); color: color-mix(in oklab, var(--color-base-content) 60%, transparent); }
.ng-tag-manual {
  padding: 0 4px; border-radius: 3px; font-size: 9px; font-weight: 600;
  background: color-mix(in oklab, var(--color-warning) 18%, transparent);
  color: color-mix(in oklab, var(--color-warning) 85%, black);
}

/* ===== 底部双栏 / 代码 ===== */
.ng-bottom-split { height: 210px; display: flex; flex-direction: column; border-top: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent); background: var(--color-base-100); }
.ng-tab { padding: 2px 10px; border: 0; border-radius: 4px 4px 0 0; background: transparent; color: color-mix(in oklab, var(--color-base-content) 55%, transparent); font-size: 11px; cursor: pointer; }
.ng-tab-active { background: var(--color-primary); color: var(--color-primary-content); }
.ng-code-wrap { border: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent); border-radius: 6px; overflow: auto; }
.ng-code {
  margin: 0; flex: 1; min-height: 0; overflow: auto;
  padding: 8px 10px;
  font-family: ui-monospace, 'SF Mono', Menlo, monospace;
  font-size: 11px; line-height: 1.7;
  white-space: pre-wrap; word-break: break-all;
  color: var(--color-base-content);
  background: var(--color-base-100);
}
.ng-code-full { display: block; }
.ng-code-full > span { display: flex; gap: 10px; }
.ng-ln { width: 26px; flex-shrink: 0; text-align: right; color: color-mix(in oklab, var(--color-base-content) 30%, transparent); user-select: none; }
.ng-sql-comment { color: color-mix(in oklab, var(--color-base-content) 40%, transparent); font-style: italic; }
.ng-sql-alter { color: #2563eb; }
.ng-sql-create { color: #16a34a; }
.ng-sql-drop { color: #dc2626; }

/* ===== 底部栏 ===== */
.ng-footer {
  display: flex; align-items: center; justify-content: space-between;
  padding: 6px 10px;
  border-top: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
  background: var(--color-base-200);
}
.ng-btn {
  display: inline-flex; align-items: center; gap: 4px;
  height: 26px; padding: 0 10px; border-radius: 5px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  background: var(--color-base-100); color: var(--color-base-content);
  font-size: 11.5px; cursor: pointer; white-space: nowrap;
  transition: background 0.12s;
}
.ng-btn:hover:not(:disabled) { background: var(--color-base-200); }
.ng-btn:disabled { opacity: 0.4; cursor: not-allowed; }
.ng-btn-text { border-color: transparent; background: transparent; }
.ng-btn-primary {
  border-color: var(--color-primary); background: var(--color-primary); color: var(--color-primary-content);
}
.ng-btn-primary:hover:not(:disabled) { background: color-mix(in oklab, var(--color-primary) 85%, black); }
.ng-menu-item {
  display: block; width: 100%; padding: 5px 12px; border: 0;
  background: transparent; color: var(--color-base-content);
  font-size: 11.5px; text-align: left; cursor: pointer;
}
.ng-menu-item:hover { background: var(--color-base-200); }
</style>
