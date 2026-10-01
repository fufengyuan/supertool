<template>
  <!-- Navicat 风格「数据同步」向导：连接选择 → 对象选择 → 结果 → 部署脚本 → 执行 -->
  <div class="ng-wizard flex flex-col h-full w-full min-w-0 overflow-hidden bg-base-100 text-base-content">
    <!-- ===== 顶部标题栏：源 ⬌ 目标 ===== -->
    <header class="ng-header shrink-0">
      <div class="flex items-center justify-center gap-4 py-3">
        <div class="flex flex-col items-center min-w-[150px] max-w-[220px]">
          <span class="text-[13px] font-semibold truncate max-w-full" :title="sourceConn?.name">{{ sourceConn?.name || '请选择源' }}</span>
          <span class="text-[11px] text-base-content/50 truncate max-w-full">{{ sourceDb || '—' }}</span>
        </div>
        <span class="ng-db-icon ng-db-icon-src" aria-hidden="true"></span>
        <SvgIcon name="arrowRight" size="20" class="text-base-content/35 shrink-0" />
        <span class="ng-db-icon ng-db-icon-tgt" aria-hidden="true"></span>
        <div class="flex flex-col items-center min-w-[150px] max-w-[220px]">
          <span class="text-[13px] font-semibold truncate max-w-full" :title="targetConn?.name">{{ targetConn?.name || '请选择目标' }}</span>
          <span class="text-[11px] text-base-content/50 truncate max-w-full">{{ targetDb || '—' }}</span>
        </div>
      </div>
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
            <select v-model="sourceDb" class="ng-select" :disabled="!sourceId || loadingSourceDb" @change="onSourceDbChange">
              <option value="">{{ loadingSourceDb ? '加载中...' : '选择数据库' }}</option>
              <option v-for="d in sourceDatabases" :key="d" :value="d">{{ d }}</option>
            </select>
          </label>
          <div class="ng-info-card">
            <h5>信息</h5>
            <dl>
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
            <select v-model="targetDb" class="ng-select" :disabled="!targetId || loadingTargetDb" @change="onTargetDbChange">
              <option value="">{{ loadingTargetDb ? '加载中...' : '选择数据库' }}</option>
              <option v-for="d in targetDatabases" :key="d" :value="d">{{ d }}</option>
            </select>
          </label>
          <div class="ng-info-card">
            <h5>信息</h5>
            <dl>
              <div><dt>项目</dt><dd>我的连接</dd></div>
              <div><dt>数据库类型</dt><dd>{{ targetConn ? dbTypeLabel(targetConn.type) : '--' }}</dd></div>
              <div><dt>名称</dt><dd>{{ targetConn?.name || '--' }}</dd></div>
              <div><dt>主机</dt><dd>{{ targetConn?.host || '--' }}</dd></div>
              <div><dt>端口</dt><dd>{{ targetConn?.port ?? '--' }}</dd></div>
              <div><dt>服务器版本</dt><dd>{{ targetVersion || '--' }}</dd></div>
            </dl>
          </div>
          <!-- 同步选项 -->
          <div class="ng-info-card mt-3">
            <h5>同步选项</h5>
            <label class="ng-field ng-field-inline">
              <span>同步模式</span>
              <select v-model="syncMode" class="ng-select ng-select-sm">
                <option value="full">完整（新增 + 更新 + 删除）</option>
                <option value="insert_only">仅新增</option>
                <option value="update_only">仅更新</option>
              </select>
            </label>
            <label class="flex items-center gap-2 py-1 text-[11px] cursor-pointer">
              <input type="checkbox" class="checkbox checkbox-xs" v-model="useTransaction" />
              <span>使用事务（失败自动回滚）</span>
            </label>
          </div>
        </section>
      </div>

      <!-- ---------- 步骤 2：对象选择 + 对比字段 ---------- -->
      <div v-else-if="step === 2" class="p-4 max-w-[1100px] mx-auto">
        <div class="flex items-center gap-2 mb-2">
          <span class="text-xs font-semibold text-base-content/70">选择要同步数据的表</span>
          <div class="flex-1"></div>
          <button class="ng-btn" @click="selectAllTables">全选</button>
          <button class="ng-btn" @click="selectNone">清空</button>
        </div>
        <div class="ng-list">
          <div v-for="t in commonTablesList" :key="'c-' + t" class="ng-list-row">
            <label class="flex items-center gap-2 flex-1 min-w-0 cursor-pointer">
              <input type="checkbox" class="checkbox checkbox-xs" :value="t" v-model="selectedTables" @change="onTableToggle(t)" />
              <span class="font-mono text-xs truncate" :title="t">{{ t }}</span>
            </label>
            <span class="ng-tag ng-tag-common">共有</span>
          </div>
          <div v-for="t in sourceOnlyTables" :key="'s-' + t" class="ng-list-row ng-list-row-dim" title="仅源端有，无法同步数据">
            <span class="flex items-center gap-2 flex-1 min-w-0 pl-5">
              <span class="font-mono text-xs truncate">{{ t }}</span>
            </span>
            <span class="ng-tag ng-tag-src">仅源</span>
          </div>
          <div v-for="t in targetOnlyTables" :key="'t-' + t" class="ng-list-row ng-list-row-dim" title="仅目标端有，无法同步数据">
            <span class="flex items-center gap-2 flex-1 min-w-0 pl-5">
              <span class="font-mono text-xs truncate">{{ t }}</span>
            </span>
            <span class="ng-tag ng-tag-tgt">仅目标</span>
          </div>
          <div v-if="!commonTablesList.length" class="p-6 text-center text-xs text-base-content/50 italic">
            两个数据库没有共有的表，无法进行数据同步
          </div>
        </div>

        <!-- 对比字段配置 -->
        <div v-if="selectedTables.length" class="ng-info-card mt-3">
          <h5>
            对比字段
            <span class="font-normal normal-case tracking-normal text-base-content/50 ml-1">（默认主键，可切换为其他业务字段）</span>
          </h5>
          <div v-for="table in selectedTables" :key="'pk-' + table" class="flex items-start gap-2 py-1">
            <span class="font-mono text-[11.5px] min-w-[130px] font-medium pt-1 truncate" :title="table">{{ table }}</span>
            <div v-if="tableColumns[table]" class="pk-select-wrapper flex-1 relative min-w-0">
              <div class="ng-pk-box" :class="{ 'ng-pk-box-open': openDropdown === table }" @click="toggleDropdown(table)">
                <span v-if="compareKeys[table]?.length" class="flex flex-wrap gap-1 flex-1">
                  <span v-for="key in compareKeys[table]" :key="key" class="ng-pk-chip"
                        :class="tablePrimaryKeys[table]?.includes(key) ? 'ng-pk-chip-pk' : 'ng-pk-chip-biz'">
                    {{ key }}
                    <span class="ng-pk-chip-x" @click.stop="removeCompareKey(table, key)">×</span>
                  </span>
                </span>
                <span v-else class="text-[11px] text-base-content/40">未配置对比字段</span>
                <span class="text-[10px] ml-auto text-base-content/40 transition-transform" :class="{ 'rotate-180': openDropdown === table }">▾</span>
              </div>
              <div v-if="openDropdown === table" class="ng-pk-menu">
                <div v-for="col in tableColumns[table]" :key="col" class="ng-pk-item" :class="{ 'ng-pk-item-on': compareKeys[table]?.includes(col) }" @click="toggleCompareKey(table, col)">
                  <span class="ng-pk-check" :class="{ 'ng-pk-check-on': compareKeys[table]?.includes(col) }">
                    {{ compareKeys[table]?.includes(col) ? '✓' : '' }}
                  </span>
                  <span class="font-mono text-[11.5px] flex-1 truncate">{{ col }}</span>
                  <span v-if="tablePrimaryKeys[table]?.includes(col)" class="ng-tag-pk">PK</span>
                </div>
              </div>
            </div>
            <span v-else class="text-[11px] text-base-content/50 flex items-center gap-1 pt-1">
              <span class="loading loading-spinner loading-xs"></span> 读取中...
            </span>
          </div>
        </div>
        <div class="mt-2 text-xs text-base-content/60">已选 {{ selectedTables.length }} 张表</div>
      </div>

      <!-- ---------- 步骤 3：对比结果 ---------- -->
      <div v-else-if="step === 3" class="flex flex-col h-full">
        <div class="flex items-center gap-2 px-3 py-2 border-b border-base-content/10 shrink-0">
          <select v-model="groupMode" class="ng-select ng-select-sm">
            <option value="action">按操作分组</option>
            <option value="table">按表分组</option>
          </select>
          <div class="flex-1"></div>
          <span class="ng-stat ng-stat-add">新增 {{ totalInserts }}</span>
          <span class="ng-stat ng-stat-mod">更新 {{ totalUpdates }}</span>
          <span class="ng-stat ng-stat-del">删除 {{ totalDeletes }}</span>
        </div>

        <div class="ng-grid-head-data shrink-0">
          <span>主键 / 行标识</span>
          <span class="text-center">操作</span>
          <span>差异内容</span>
        </div>

        <div class="flex-1 overflow-auto min-h-0">
          <template v-for="g in groupedDiffs" :key="g.key">
            <div class="ng-group-row" @click="toggleGroup(g.key)">
              <span class="flex items-center gap-1.5 min-w-0">
                <span class="text-[9px] text-base-content/50 w-2.5">{{ expandedGroups.has(g.key) ? '▼' : '▶' }}</span>
                <input type="checkbox" class="checkbox checkbox-xs" :checked="isGroupFullySelected(g)" :indeterminate="isGroupPartial(g)" @click.stop @change="toggleGroupSelect(g)" />
                <span class="ng-action-icon" :class="g.iconClass" v-html="g.icon"></span>
                <span class="text-xs font-medium truncate">{{ g.label }} (已选择 {{ selectedInGroup(g) }} 行 (共 {{ g.items.length }} 行))</span>
              </span>
              <span class="text-center">
                <span class="ng-action-icon" :class="g.iconClass" v-html="g.icon"></span>
              </span>
              <span></span>
            </div>
            <template v-if="expandedGroups.has(g.key)">
              <template v-for="it in g.items" :key="it.key">
                <div class="ng-diff-row-data" @click="toggleItem(it)">
                  <span class="flex items-center gap-1.5 min-w-0">
                    <span class="w-2.5"></span>
                    <input type="checkbox" class="checkbox checkbox-xs" :checked="it.selected" :disabled="it.isNoOp" @click.stop @change="toggleItem(it)" />
                    <span class="font-mono text-[11.5px] truncate" :title="it.keyLabel">{{ it.keyLabel }}</span>
                  </span>
                  <span class="text-center">
                    <span class="ng-action-icon" :class="it.iconClass" :title="it.actionLabel" v-html="it.icon"></span>
                  </span>
                  <span class="flex items-center gap-1.5 min-w-0">
                    <span class="font-mono text-[11.5px] truncate flex-1" :title="it.summary">{{ it.summary }}</span>
                    <button v-if="it.hasDetail" class="ng-btn ng-btn-mini" @click.stop="toggleDetail(it.key)">
                      {{ expandedDetail.has(it.key) ? '收起' : '详情' }}
                    </button>
                  </span>
                </div>
                <!-- 字段级差异明细 -->
                <div v-if="expandedDetail.has(it.key) && it.changedCols.length" class="ng-detail-panel">
                  <table class="w-full border-collapse text-[11px]">
                    <thead>
                      <tr>
                        <th class="ng-detail-th">列名</th>
                        <th class="ng-detail-th">源值</th>
                        <th class="ng-detail-th">目标值</th>
                      </tr>
                    </thead>
                    <tbody>
                      <tr v-for="col in it.changedCols" :key="col.name">
                        <td class="ng-detail-td font-mono font-semibold">{{ col.name }}</td>
                        <td class="ng-detail-td font-mono text-error">{{ formatCellValue(col.sourceVal) }}</td>
                        <td class="ng-detail-td font-mono text-success">{{ formatCellValue(col.targetVal) }}</td>
                      </tr>
                    </tbody>
                  </table>
                </div>
                <!-- 整行数据（新增/删除） -->
                <div v-else-if="expandedDetail.has(it.key) && it.rowJson" class="ng-detail-panel">
                  <pre class="ng-detail-pre">{{ it.rowJson }}</pre>
                </div>
              </template>
            </template>
          </template>
          <div v-if="!filteredDiffs.length" class="p-8 text-center text-xs text-base-content/50">
            <SvgIcon name="checkCircle" size="18" class="text-success mb-2" />
            <div>所选表数据完全一致，无需同步</div>
          </div>
        </div>

        <!-- 底部预览 -->
        <div class="ng-bottom-split shrink-0">
          <div class="flex items-center gap-1 px-2 h-7 border-b border-base-content/10">
            <button class="ng-tab" :class="{ 'ng-tab-active': bottomTab === 'summary' }" @click="bottomTab = 'summary'">差异汇总</button>
            <button class="ng-tab" :class="{ 'ng-tab-active': bottomTab === 'deploy' }" @click="bottomTab = 'deploy'">部署脚本</button>
          </div>
          <pre class="ng-code">{{ bottomTab === 'summary' ? summaryText : deployScript }}</pre>
        </div>
      </div>

      <!-- ---------- 步骤 4：部署脚本（完整，与底部预览同源） ---------- -->
      <div v-else-if="step === 4" class="flex flex-col h-full p-4">
        <div class="flex items-center gap-2 mb-2 shrink-0">
          <span class="text-xs font-semibold text-base-content/70">部署脚本（{{ selectedSqlArray.length }} 条语句<template v-if="useTransaction">，含事务包裹</template>）</span>
          <div class="flex-1"></div>
          <button class="ng-btn ng-btn-text" @click="copyAllSql"><SvgIcon name="copy" size="12" /> 复制全部</button>
        </div>
        <div class="ng-code-wrap flex-1 min-h-0">
          <pre class="ng-code ng-code-full"><template v-for="(line, i) in deployScriptLines" :key="i"><span class="ng-ln">{{ i + 1 }}</span><code :class="sqlKindClass(line)">{{ line }}</code></template><span v-if="!deployScriptLines.length" class="text-base-content/40">没有需要执行的语句</span></pre>
        </div>
      </div>

      <!-- ---------- 步骤 5：执行结果 ---------- -->
      <div v-else class="flex flex-col items-center justify-center gap-3 p-10">
        <template v-if="execResult">
          <SvgIcon v-if="execResult.success" name="checkCircle" size="40" class="text-success" />
          <SvgIcon v-else name="alertCircle" size="40" class="text-error" />
          <h3 class="m-0 text-base font-semibold">{{ execResult.success ? '同步完成' : '同步失败' }}</h3>
          <div class="flex gap-4 text-xs">
            <span class="text-success">新增 {{ execResult.inserted }}</span>
            <span class="text-warning">更新 {{ execResult.updated }}</span>
            <span class="text-error">删除 {{ execResult.deleted }}</span>
          </div>
          <div v-if="execResult.errors.length" class="w-full max-w-[640px] max-h-[300px] overflow-auto p-3 rounded-lg bg-error/10 text-error text-[11px]">
            <div v-for="(err, i) in execResult.errors" :key="i" class="py-1 border-b border-error/20 last:border-0 font-mono">{{ err }}</div>
          </div>
        </template>
        <div v-else class="flex flex-col items-center gap-3">
          <span class="loading loading-spinner loading-md"></span>
          <span class="text-xs text-base-content/60">正在同步数据...</span>
        </div>
      </div>
    </div>

    <!-- ===== 底部操作栏 ===== -->
    <footer class="ng-footer shrink-0">
      <div class="flex items-center gap-1.5">
        <button class="ng-btn ng-btn-text" @click="showOptions = !showOptions">选项</button>
        <span class="text-[10.5px] text-base-content/40">
          模式：{{ syncModeLabel }}<template v-if="useTransaction"> · 事务</template>
        </span>
      </div>
      <div class="flex items-center gap-1.5">
        <template v-if="step === 1">
          <button class="ng-btn ng-btn-primary" :disabled="!canGoStep2" @click="goStep2">比较</button>
        </template>
        <template v-else-if="step === 2">
          <button class="ng-btn" @click="step = 1">上一步</button>
          <button class="ng-btn ng-btn-primary" :disabled="!canCompare || comparing" @click="startCompare">
            {{ comparing ? '正在比较...' : '比较' }}
          </button>
        </template>
        <template v-else-if="step === 3">
          <button class="ng-btn" @click="step = 2">上一步</button>
          <button class="ng-btn" :disabled="comparing" @click="startCompare">重新比较</button>
          <button class="ng-btn ng-btn-primary" :disabled="!selectedSqlArray.length" @click="step = 4">下一步</button>
        </template>
        <template v-else-if="step === 4">
          <button class="ng-btn" @click="step = 3">上一步</button>
          <button class="ng-btn" :disabled="comparing" @click="startCompare">重新比较</button>
          <button class="ng-btn ng-btn-primary" :disabled="!selectedSqlArray.length || executing" @click="executeSync">
            {{ executing ? '执行中...' : '开始' }}
          </button>
        </template>
        <template v-else>
          <button class="ng-btn ng-btn-primary" @click="closeWizard">完成</button>
        </template>
      </div>
    </footer>

    <!-- 对比进度浮层 -->
    <Teleport to="body">
      <div v-if="comparing" class="fixed inset-0 z-[2000] flex items-center justify-center bg-black/30">
        <div class="w-[420px] max-w-[90vw] rounded-xl bg-base-100 p-5 shadow-2xl">
          <div class="flex items-center gap-2.5 mb-3">
            <span class="loading loading-spinner loading-sm text-primary"></span>
            <span class="text-sm font-semibold">正在比较表数据...</span>
          </div>
          <div class="text-xs text-base-content/60 mb-2">表 {{ compareProgress }} / {{ Math.max(selectedTables.length, 1) }}</div>
          <div class="h-1.5 rounded-full bg-base-200 overflow-hidden">
            <div class="h-full bg-primary transition-all duration-200" :style="{ width: progressPct + '%' }"></div>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- 选项抽屉 -->
    <Teleport to="body">
      <div v-if="showOptions" class="fixed inset-0 z-[2000] flex items-center justify-center bg-black/30" @click="showOptions = false">
        <div class="w-[440px] max-w-[90vw] rounded-xl bg-base-100 p-4 shadow-2xl" @click.stop>
          <h4 class="m-0 mb-3 text-sm font-semibold">选项</h4>
          <label class="ng-field ng-field-inline">
            <span>同步模式</span>
            <select v-model="syncMode" class="ng-select ng-select-sm">
              <option value="full">完整（新增 + 更新 + 删除）</option>
              <option value="insert_only">仅新增</option>
              <option value="update_only">仅更新</option>
            </select>
          </label>
          <label class="flex items-center gap-2 py-1.5 text-xs cursor-pointer">
            <input type="checkbox" class="checkbox checkbox-xs" v-model="useTransaction" />
            <span>使用事务（失败自动回滚）</span>
          </label>
          <label class="flex items-center gap-2 py-1.5 text-xs cursor-pointer">
            <input type="checkbox" class="checkbox checkbox-xs" v-model="options.batchInsert" />
            <span>批量插入（每批 100 行）</span>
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
import { ref, computed, watch, onMounted, onUnmounted } from 'vue'
import { getTauriAPI } from '../../utils/tauri-api'
import { useDBManager } from '../../composables/useDBManager'
import { useToast } from '../../composables/useToast'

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
    if (res?.success) {sourceDatabases.value = (res as any).databases || []}
    else if ((res as any)?.error) {toast.error('获取源数据库列表失败: ' + (res as any).error)}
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
    if (res?.success) {targetDatabases.value = (res as any).databases || []}
    else if ((res as any)?.error) {toast.error('获取目标数据库列表失败: ' + (res as any).error)}
    targetVersion.value = await fetchVersion(targetId.value)
  } catch (e: unknown) {
    toast.error('获取目标数据库列表失败: ' + (e instanceof Error ? e.message : String(e)))
  } finally {
    loadingTargetDb.value = false
  }
}

async function onSourceDbChange() {
  sourceTables.value = []
  await loadSourceTables()
}
async function onTargetDbChange() {
  targetTables.value = []
  await loadTargetTables()
}

// ============ 表清单 ============
const sourceTables = ref<string[]>([])
const targetTables = ref<string[]>([])
const selectedTables = ref<string[]>([])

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

const canGoStep2 = computed(() => !!(sourceId.value && targetId.value && sourceDb.value && targetDb.value))
const canCompare = computed(() =>
  selectedTables.value.length > 0 &&
  selectedTables.value.every(t => (compareKeys.value[t]?.length ?? 0) > 0)
)

// ============ 对比字段配置 ============
const tableColumns = ref<Record<string, string[]>>({})
const tablePrimaryKeys = ref<Record<string, string[]>>({})
const compareKeys = ref<Record<string, string[]>>({})
const openDropdown = ref<string | null>(null)

async function autoFetchTableMeta(tables: string[]) {
  for (const table of tables) {
    if (tableColumns.value[table]) {continue}
    try {
      const structRes: any = await getTauriAPI().dbGetTableStructure(targetId.value, table, targetDb.value)
      const rows: any[] = Array.isArray(structRes?.rows) ? structRes.rows : (Array.isArray(structRes) ? structRes : [])
      if (rows.length > 0) {
        tableColumns.value = { ...tableColumns.value, [table]: rows.map((c: any) => c.COLUMN_NAME || c.column_name || c.name).filter(Boolean) }
      }
      const pkRes: any = await getTauriAPI().dbGetTablePrimaryKeys(targetId.value, table, targetDb.value)
      if (pkRes?.success && pkRes.primaryKeys?.length) {
        tablePrimaryKeys.value = { ...tablePrimaryKeys.value, [table]: pkRes.primaryKeys }
        if (!compareKeys.value[table]?.length) {
          compareKeys.value = { ...compareKeys.value, [table]: [...pkRes.primaryKeys] }
        }
      }
    } catch { /* 用户后手配置 */ }
  }
}

function onTableToggle(table: string) {
  // 勾选后按需拉取该表的列清单与主键（幂等，已有缓存则跳过）
  if (selectedTables.value.includes(table)) {
    void autoFetchTableMeta([table])
  }
}

function selectAllTables() {
  selectedTables.value = [...commonTablesList.value]
  void autoFetchTableMeta(commonTablesList.value)
}
function selectNone() {
  selectedTables.value = []
  tableColumns.value = {}
  tablePrimaryKeys.value = {}
  compareKeys.value = {}
  openDropdown.value = null
}

function toggleDropdown(table: string) {
  openDropdown.value = openDropdown.value === table ? null : table
}
function toggleCompareKey(table: string, col: string) {
  const cur = compareKeys.value[table] ? [...compareKeys.value[table]] : []
  const idx = cur.indexOf(col)
  if (idx >= 0) {cur.splice(idx, 1)} else {cur.push(col)}
  compareKeys.value = { ...compareKeys.value, [table]: cur }
}
function removeCompareKey(table: string, key: string) {
  compareKeys.value = { ...compareKeys.value, [table]: (compareKeys.value[table] || []).filter(k => k !== key) }
}

function closeDropdown(event: MouseEvent) {
  const target = event.target as HTMLElement
  if (!target.closest('.pk-select-wrapper')) {openDropdown.value = null}
}
onMounted(() => {
  document.addEventListener('click', closeDropdown)
  void db.loadConnections()
})
onUnmounted(() => { document.removeEventListener('click', closeDropdown) })

async function goStep2() {
  step.value = 2
  if (!sourceTables.value.length) {await loadSourceTables()}
  if (!targetTables.value.length) {await loadTargetTables()}
  if (!selectedTables.value.length) {
    selectedTables.value = [...commonTablesList.value]
    void autoFetchTableMeta(commonTablesList.value)
  }
}

// ============ 对比 ============
const syncMode = ref('full')
const useTransaction = ref(true)
const options = ref({ batchInsert: true })
const showOptions = ref(false)
const syncModeLabel = computed(() => {
  const m: Record<string, string> = { full: '完整', insert_only: '仅新增', update_only: '仅更新' }
  return m[syncMode.value] || syncMode.value
})

interface DataDiffItem {
  diffType: 'insert' | 'update' | 'delete'
  primaryKey: Record<string, any>
  sourceRow?: Record<string, any>
  targetRow?: Record<string, any>
  tableName: string
}
interface DataSyncResult {
  diffs: DataDiffItem[]
  totalInserts: number
  totalUpdates: number
  totalDeletes: number
}

const result = ref<DataSyncResult | null>(null)
const comparing = ref(false)
const compareProgress = ref(0)
const executing = ref(false)
const execResult = ref<{ success: boolean; inserted: number; updated: number; deleted: number; errors: string[]; duration: number } | null>(null)
const progressPct = computed(() => {
  const total = selectedTables.value.length
  if (!total) {return comparing.value ? 30 : 0}
  return Math.min(100, Math.round((compareProgress.value / total) * 100))
})

// 同步模式 → 勾选范围
const allowedTypes = computed<Set<string>>(() => {
  if (syncMode.value === 'insert_only') {return new Set(['insert'])}
  if (syncMode.value === 'update_only') {return new Set(['update'])}
  return new Set(['insert', 'update', 'delete'])
})

/**
 * 选中态独立存储：allDiffItems 由 result 派生的计算属性每次重算都生成新对象，
 * 直接改派生对象的字段不触发更新（同 StructureSync 的坑）。语义：默认可执行项全选，
 * 用户取消的 key 记入 deselectedKeys。
 */
const deselectedKeys = ref<Set<string>>(new Set())

async function startCompare() {
  const missing = selectedTables.value.filter(t => !compareKeys.value[t]?.length)
  if (missing.length) {
    toast.error(`以下表未配置对比字段：${missing.join(', ')}`)
    return
  }
  comparing.value = true
  result.value = null
  execResult.value = null
  compareProgress.value = 0
  deselectedKeys.value = new Set()
  expandedDetail.value = new Set()
  step.value = 3

  const allDiffs: DataDiffItem[] = []
  let nIns = 0, nUpd = 0, nDel = 0
  try {
    for (const table of selectedTables.value) {
      const pks = compareKeys.value[table]
      if (!pks?.length) {continue}
      const structRes: any = await getTauriAPI().dbGetTableStructure(sourceId.value, table, sourceDb.value)
      const rows: any[] = Array.isArray(structRes?.rows) ? structRes.rows : (Array.isArray(structRes) ? structRes : [])
      const columns = rows.map((c: any) => c.COLUMN_NAME || c.column_name || c.name).filter(Boolean)

      const res: any = await getTauriAPI().dbCompareData({
        sourceId: sourceId.value,
        targetId: targetId.value,
        table,
        primaryKeys: JSON.parse(JSON.stringify(pks)),
        columns: JSON.parse(JSON.stringify(columns)),
        sourceDb: sourceDb.value,
        targetDb: targetDb.value,
        tablePrimaryKeys: JSON.parse(JSON.stringify(tablePrimaryKeys.value[table] || [])),
      })
      compareProgress.value++
      if (res?.success && res.result?.diffs) {
        for (const d of res.result.diffs as DataDiffItem[]) {d.tableName = table}
        allDiffs.push(...res.result.diffs)
        nIns += res.result.totalInserts || 0
        nUpd += res.result.totalUpdates || 0
        nDel += res.result.totalDeletes || 0
      }
    }
    result.value = { diffs: allDiffs, totalInserts: nIns, totalUpdates: nUpd, totalDeletes: nDel }
    // 默认展开全部分组。groupedDiffs 在「按操作」与「按表」两种模式下使用不同的 key
    // 前缀（action 用 'insert'/'update'/'delete'，table 用 't-<表名>'），
    // 两套 key 都要预置，否则切换分组模式后明细不渲染。
    expandedGroups.value = new Set([
      'insert', 'update', 'delete',
      ...new Set(allDiffs.map(d => `t-${d.tableName}`)),
    ])
  } catch (e: any) {
    toast.error('对比失败: ' + (e?.message || '未知错误'))
    step.value = 2
  } finally {
    comparing.value = false
    compareProgress.value = selectedTables.value.length
  }
}

// ============ 差异项 → 操作分类 ============
type ActionKind = 'insert' | 'update' | 'delete'

const ACTION_META: Record<ActionKind, { label: string; icon: string; iconClass: string }> = {
  insert: {
    label: '要新增的行', iconClass: 'ng-ic-add',
    icon: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>',
  },
  update: {
    label: '要更新的行', iconClass: 'ng-ic-mod',
    icon: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><line x1="5" y1="12" x2="19" y2="12"/><polyline points="12 5 19 12 12 19"/></svg>',
  },
  delete: {
    label: '要删除的行', iconClass: 'ng-ic-del',
    icon: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><line x1="6" y1="6" x2="18" y2="18"/><line x1="18" y1="6" x2="6" y2="18"/></svg>',
  },
}

interface DiffItem {
  key: string
  tableName: string
  diffType: ActionKind
  action: ActionKind
  keyLabel: string
  summary: string
  changedCols: Array<{ name: string; sourceVal: unknown; targetVal: unknown }>
  rowJson: string
  hasDetail: boolean
  selected: boolean
  isNoOp: boolean
  icon: string
  iconClass: string
  actionLabel: string
  raw: DataDiffItem
}

/** 找出源行与目标行之间发生变化的列 */
function getChangedColumns(src?: Record<string, any>, tgt?: Record<string, any>) {
  if (!src || !tgt) {return []}
  const out: Array<{ name: string; sourceVal: unknown; targetVal: unknown }> = []
  for (const k of new Set([...Object.keys(src), ...Object.keys(tgt)])) {
    const a = src[k], b = tgt[k]
    if (String(a ?? '') !== String(b ?? '')) {out.push({ name: k, sourceVal: a, targetVal: b })}
  }
  return out
}

function formatCellValue(v: unknown): string {
  if (v === null || v === undefined) {return 'NULL'}
  if (typeof v === 'object') {return JSON.stringify(v)}
  return String(v)
}

const allDiffItems = computed<DiffItem[]>(() => {
  if (!result.value) {return []}
  return result.value.diffs.map((d, i) => {
    const action = d.diffType as ActionKind
    const meta = ACTION_META[action] ?? ACTION_META.update
    const key = `${d.tableName}-${d.diffType}-${i}`
    const inScope = allowedTypes.value.has(d.diffType)
    const selected = inScope && !deselectedKeys.value.has(key)
    const changedCols = action === 'update' ? getChangedColumns(d.sourceRow, d.targetRow) : []
    const rowJson = action === 'insert'
      ? (d.sourceRow ? JSON.stringify(d.sourceRow, null, 2) : '')
      : (action === 'delete' && d.targetRow ? JSON.stringify(d.targetRow, null, 2) : '')
    // 差异内容摘要
    let summary = '—'
    if (action === 'update') {
      summary = changedCols.length
        ? changedCols.map(c => `${c.name}: ${formatCellValue(c.targetVal)} → ${formatCellValue(c.sourceVal)}`).join('; ')
        : '所有列值相同'
    } else if (action === 'insert') {
      summary = d.sourceRow ? Object.entries(d.sourceRow).slice(0, 4).map(([k, v]) => `${k}=${formatCellValue(v)}`).join(', ') + (Object.keys(d.sourceRow).length > 4 ? ' …' : '') : '—'
    } else {
      summary = d.targetRow ? Object.entries(d.targetRow).slice(0, 4).map(([k, v]) => `${k}=${formatCellValue(v)}`).join(', ') + (Object.keys(d.targetRow).length > 4 ? ' …' : '') : '—'
    }
    return {
      key,
      tableName: d.tableName,
      diffType: action,
      action,
      keyLabel: formatPrimaryKey(d.primaryKey),
      summary,
      changedCols,
      rowJson,
      hasDetail: changedCols.length > 0 || !!rowJson,
      selected,
      isNoOp: !inScope,
      icon: meta.icon,
      iconClass: meta.iconClass,
      actionLabel: inScope ? meta.label : `${meta.label}（当前同步模式不包含）`,
      raw: d,
    }
  })
})

function formatPrimaryKey(pk: Record<string, any>): string {
  if (!pk || !Object.keys(pk).length) {return '—'}
  return Object.entries(pk).map(([k, v]) => `${k}=${formatCellValue(v)}`).join(', ')
}

/** 当前生效（勾选且模式允许）的差异项 */
const filteredDiffs = computed(() => allDiffItems.value.filter(i => i.selected && !i.isNoOp))
const totalInserts = computed(() => allDiffItems.value.filter(i => i.diffType === 'insert').length)
const totalUpdates = computed(() => allDiffItems.value.filter(i => i.diffType === 'update').length)
const totalDeletes = computed(() => allDiffItems.value.filter(i => i.diffType === 'delete').length)

function toggleItem(it: DiffItem) {
  if (it.isNoOp) {return}
  const next = new Set(deselectedKeys.value)
  if (next.has(it.key)) {next.delete(it.key)} else {next.add(it.key)}
  deselectedKeys.value = next
}

// ============ 分组 ============
const groupMode = ref<'action' | 'table'>('action')
const expandedGroups = ref<Set<string>>(new Set())
const expandedDetail = ref<Set<string>>(new Set())

function toggleGroup(key: string) {
  const s = new Set(expandedGroups.value)
  if (s.has(key)) {s.delete(key)} else {s.add(key)}
  expandedGroups.value = s
}
function toggleDetail(key: string) {
  const s = new Set(expandedDetail.value)
  if (s.has(key)) {s.delete(key)} else {s.add(key)}
  expandedDetail.value = s
}

interface DiffGroup {
  key: string
  label: string
  icon: string
  iconClass: string
  items: DiffItem[]
}

const groupedDiffs = computed<DiffGroup[]>(() => {
  if (groupMode.value === 'table') {
    const map = new Map<string, DiffItem[]>()
    for (const it of allDiffItems.value) {
      if (!map.has(it.tableName)) {map.set(it.tableName, [])}
      map.get(it.tableName)!.push(it)
    }
    return [...map.entries()].map(([tableName, items]) => {
      const meta = ACTION_META[items[0]?.action ?? 'update']
      return { key: `t-${tableName}`, label: tableName, icon: meta.icon, iconClass: meta.iconClass, items }
    })
  }
  const order: ActionKind[] = ['insert', 'update', 'delete']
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
  const sel = g.items.filter(i => !i.isNoOp)
  return sel.length > 0 && sel.every(i => i.selected)
}
function isGroupPartial(g: DiffGroup): boolean {
  const sel = g.items.filter(i => !i.isNoOp)
  const n = sel.filter(i => i.selected).length
  return n > 0 && n < sel.length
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
const bottomTab = ref<'summary' | 'deploy'>('deploy')
const summaryText = computed(() => {
  const lines: string[] = []
  for (const g of groupedDiffs.value) {
    lines.push(`${g.label}：${g.items.length} 行（已选 ${selectedInGroup(g)}）`)
    for (const it of g.items) {
      lines.push(`  - ${it.keyLabel}  ${it.summary}`)
    }
    lines.push('')
  }
  return lines.join('\n') || '无差异'
})
const deployScript = computed(() => buildFullScript(selectedSqlArray.value))
/** 部署脚本按行拆分，供步骤 4 带行号渲染（与底部预览同源，避免两处不一致） */
const deployScriptLines = computed(() => deployScript.value.split('\n'))

function buildFullScript(sqls: string[]): string {
  if (!sqls.length) {return '-- 没有需要执行的语句'}
  const parts: string[] = []
  if (useTransaction.value) {parts.push('START TRANSACTION;')}
  for (const s of sqls) {parts.push(s.trim())}
  if (useTransaction.value) {parts.push('COMMIT;')}
  return parts.join('\n')
}

function sqlKindClass(sql: string): string {
  const s = sql.trim().toUpperCase()
  if (s.startsWith('--')) {return 'ng-sql-comment'}
  if (s.startsWith('INSERT')) {return 'ng-sql-create'}
  if (s.startsWith('UPDATE')) {return 'ng-sql-alter'}
  if (s.startsWith('DELETE')) {return 'ng-sql-drop'}
  if (s.startsWith('START') || s.startsWith('COMMIT')) {return 'ng-sql-comment'}
  return ''
}

// ============ SQL 生成 ============
function escapeIdentifier(name: string): string {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(name) ? name : `\`${name.replace(/`/g, '``')}\``
}
function formatSqlValue(val: unknown): string {
  if (val === null || val === undefined) {return 'NULL'}
  if (typeof val === 'number') {return String(val)}
  if (typeof val === 'boolean') {return val ? '1' : '0'}
  return "'" + String(val).replace(/'/g, "''") + "'"
}

const selectedSqlArray = computed(() => {
  const sqls: string[] = []
  for (const it of filteredDiffs.value) {
    const d = it.raw
    const table = escapeIdentifier(d.tableName)
    if (d.diffType === 'insert' && d.sourceRow) {
      const cols = Object.keys(d.sourceRow).map(escapeIdentifier).join(', ')
      const vals = Object.values(d.sourceRow).map(formatSqlValue).join(', ')
      sqls.push(`INSERT INTO ${table} (${cols}) VALUES (${vals});`)
    } else if (d.diffType === 'update' && d.sourceRow && d.primaryKey) {
      // SET 子句必须排除主键列：主键只用于定位行，改它会连带破坏 WHERE 的语义
      const pkCols = new Set(Object.keys(d.primaryKey))
      const sets = Object.entries(d.sourceRow)
        .filter(([k]) => !pkCols.has(k))
        .map(([k, v]) => `${escapeIdentifier(k)} = ${formatSqlValue(v)}`)
        .join(', ')
      const where = Object.entries(d.primaryKey).map(([k, v]) => `${escapeIdentifier(k)} = ${formatSqlValue(v)}`).join(' AND ')
      // 除主键外没有其他列可更新时跳过（否则会生成非法的 `SET ` 空子句）
      if (sets) {sqls.push(`UPDATE ${table} SET ${sets} WHERE ${where};`)}
    } else if (d.diffType === 'delete' && d.primaryKey) {
      const where = Object.entries(d.primaryKey).map(([k, v]) => `${escapeIdentifier(k)} = ${formatSqlValue(v)}`).join(' AND ')
      sqls.push(`DELETE FROM ${table} WHERE ${where};`)
    }
  }
  return sqls
})

async function copyAllSql() {
  if (!selectedSqlArray.value.length) {toast.warning('没有可复制的语句'); return}
  try {
    await navigator.clipboard.writeText(buildFullScript(selectedSqlArray.value))
    toast.success(`已复制 ${selectedSqlArray.value.length} 条语句`)
  } catch {
    toast.error('复制失败')
  }
}

// ============ 执行 ============
async function executeSync() {
  step.value = 5
  executing.value = true
  try {
    const byTable = new Map<string, DiffItem[]>()
    for (const it of filteredDiffs.value) {
      if (!byTable.has(it.tableName)) {byTable.set(it.tableName, [])}
      byTable.get(it.tableName)!.push(it)
    }
    let nIns = 0, nUpd = 0, nDel = 0
    const errors: string[] = []
    const startedAt = performance.now()

    for (const [table, items] of byTable) {
      const pks = compareKeys.value[table]
      if (!pks?.length) {errors.push(`表 ${table} 未配置对比字段`); continue}
      const structRes: any = await getTauriAPI().dbGetTableStructure(sourceId.value, table, sourceDb.value)
      const rows: any[] = Array.isArray(structRes?.rows) ? structRes.rows : (Array.isArray(structRes) ? structRes : [])
      const columns = rows.map((c: any) => c.COLUMN_NAME || c.column_name || c.name).filter(Boolean)

      const payload = JSON.parse(JSON.stringify({
        sourceConnectionId: sourceId.value,
        targetConnectionId: targetId.value,
        tableName: table,
        primaryKeys: pks,
        tablePrimaryKeys: tablePrimaryKeys.value[table] || [],
        columns,
        diffs: items.map(i => i.raw),
        useTransaction: useTransaction.value,
        batchSize: options.value.batchInsert ? 100 : 1,
        sourceDbName: sourceDb.value,
        targetDbName: targetDb.value,
      }))
      const res: any = await getTauriAPI().dbExecuteDataSync(payload)
      if (res?.success) {
        nIns += res.inserted || 0
        nUpd += res.updated || 0
        nDel += res.deleted || 0
      } else {
        if (res?.errors) {errors.push(...res.errors)}
        if (res?.error) {errors.push(res.error)}
        if (!res?.errors && !res?.error) {errors.push(`表 ${table} 同步失败`)}
      }
    }
    execResult.value = {
      success: errors.length === 0,
      inserted: nIns, updated: nUpd, deleted: nDel,
      errors,
      duration: Math.round(performance.now() - startedAt),
    }
  } catch (e: any) {
    execResult.value = { success: false, inserted: 0, updated: 0, deleted: 0, errors: [e?.message || '执行失败'], duration: 0 }
  } finally {
    executing.value = false
  }
}

function closeWizard() {
  reset()
  step.value = 1
}
function reset() {
  result.value = null
  execResult.value = null
  deselectedKeys.value = new Set()
  expandedGroups.value = new Set()
  expandedDetail.value = new Set()
  compareProgress.value = 0
  comparing.value = false
}

watch(syncMode, () => { deselectedKeys.value = new Set() })
watch(selectedTables, (n, o) => {
  if (result.value && JSON.stringify(n) !== JSON.stringify(o)) {result.value = null}
})
</script>

<style scoped>
/* ===== 顶部 ===== */
.ng-header {
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
  background: var(--color-base-200);
}
.ng-db-icon { width: 18px; height: 22px; border-radius: 3px; flex-shrink: 0; box-shadow: inset 0 0 0 1px rgba(0,0,0,0.12); }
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
.ng-field-inline { flex-direction: row; align-items: center; gap: 8px; }
.ng-field-inline > span { width: 64px; flex-shrink: 0; }
.ng-select {
  width: 100%; height: 28px; padding: 0 8px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 5px; background: var(--color-base-100); color: var(--color-base-content);
  font-size: 12px;
}
.ng-select:disabled { opacity: 0.5; }
.ng-select-sm { width: auto; height: 24px; font-size: 11px; }

.ng-info-card {
  margin-top: 12px; padding: 10px 12px; border-radius: 6px;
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
  max-height: 340px; overflow-y: auto;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
  border-radius: 6px; background: var(--color-base-100);
}
.ng-list-row {
  display: flex; align-items: center; gap: 8px;
  padding: 3px 10px; border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 6%, transparent);
}
.ng-list-row:last-child { border-bottom: 0; }
.ng-list-row:hover { background: var(--color-base-200); }
.ng-list-row-dim { opacity: 0.55; }

.ng-tag { padding: 0 6px; border-radius: 3px; font-size: 10px; font-weight: 600; flex-shrink: 0; }
.ng-tag-src { background: color-mix(in oklab, #3b82f6 15%, transparent); color: #2563eb; }
.ng-tag-tgt { background: color-mix(in oklab, #a855f7 15%, transparent); color: #9333ea; }
.ng-tag-common { background: color-mix(in oklab, #22c55e 15%, transparent); color: #16a34a; }
.ng-tag-pk { padding: 0 4px; border-radius: 3px; font-size: 9px; font-weight: 700; background: color-mix(in oklab, #22c55e 18%, transparent); color: #16a34a; }

/* ===== 对比字段选择器 ===== */
.ng-pk-box {
  display: flex; align-items: center; flex-wrap: wrap; gap: 4px;
  min-height: 28px; padding: 3px 6px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 5px; background: var(--color-base-100); cursor: pointer;
}
.ng-pk-box:hover { border-color: var(--color-primary); }
.ng-pk-box-open { border-color: var(--color-primary); box-shadow: 0 0 0 2px color-mix(in oklab, var(--color-primary) 15%, transparent); }
.ng-pk-chip {
  display: inline-flex; align-items: center; gap: 3px;
  padding: 0 5px; border-radius: 3px; font-size: 10.5px;
  font-family: ui-monospace, monospace; border: 1px solid;
}
.ng-pk-chip-pk { background: color-mix(in oklab, #22c55e 12%, transparent); color: #16a34a; border-color: color-mix(in oklab, #22c55e 30%, transparent); }
.ng-pk-chip-biz { background: color-mix(in oklab, var(--color-primary) 12%, transparent); color: var(--color-primary); border-color: color-mix(in oklab, var(--color-primary) 30%, transparent); }
.ng-pk-chip-x { cursor: pointer; opacity: 0.6; font-size: 12px; line-height: 1; }
.ng-pk-chip-x:hover { opacity: 1; }
.ng-pk-menu {
  position: absolute; top: 100%; left: 0; right: 0; z-index: 50;
  max-height: 240px; overflow-y: auto; margin-top: 2px;
  background: var(--color-base-100);
  border: 1px solid color-mix(in oklab, var(--color-base-content) 12%, transparent);
  border-radius: 6px; box-shadow: 0 6px 20px rgba(0,0,0,0.12); padding: 3px 0;
}
.ng-pk-item { display: flex; align-items: center; gap: 8px; padding: 4px 10px; cursor: pointer; }
.ng-pk-item:hover { background: var(--color-base-200); }
.ng-pk-item-on { background: color-mix(in oklab, var(--color-primary) 7%, transparent); }
.ng-pk-check {
  display: inline-flex; align-items: center; justify-content: center;
  width: 14px; height: 14px; flex-shrink: 0;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 20%, transparent);
  border-radius: 3px; font-size: 9px; color: transparent;
}
.ng-pk-check-on { background: var(--color-primary); border-color: var(--color-primary); color: var(--color-primary-content); }

/* ===== 差异表 ===== */
.ng-grid-head-data {
  display: grid; grid-template-columns: 1fr 80px 1.4fr;
  padding: 4px 10px; font-size: 11px; font-weight: 600;
  color: color-mix(in oklab, var(--color-base-content) 60%, transparent);
  background: var(--color-base-200);
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
}
.ng-group-row {
  display: grid; grid-template-columns: 1fr 80px 1.4fr;
  align-items: center; padding: 3px 10px; cursor: pointer;
  background: color-mix(in oklab, var(--color-base-content) 3%, var(--color-base-100));
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 6%, transparent);
}
.ng-group-row:hover { background: var(--color-base-200); }
.ng-diff-row-data {
  display: grid; grid-template-columns: 1fr 80px 1.4fr;
  align-items: center; padding: 2px 10px; cursor: pointer;
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 4%, transparent);
}
.ng-diff-row-data:hover { background: color-mix(in oklab, var(--color-primary) 6%, transparent); }
.ng-group-row > :first-child, .ng-group-row > :last-child,
.ng-diff-row-data > :first-child, .ng-diff-row-data > :last-child { min-width: 0; }
.ng-grid-head-data > :nth-child(2),
.ng-group-row > :nth-child(2),
.ng-diff-row-data > :nth-child(2) { display: flex; align-items: center; justify-content: center; }

.ng-action-icon { display: inline-flex; align-items: center; justify-content: center; }
.ng-ic-mod { color: #3b82f6; }
.ng-ic-add { color: #22c55e; }
.ng-ic-del { color: #ef4444; }

.ng-stat { padding: 1px 8px; border-radius: 999px; font-size: 10.5px; font-weight: 600; }
.ng-stat-mod { background: color-mix(in oklab, #3b82f6 14%, transparent); color: #2563eb; }
.ng-stat-add { background: color-mix(in oklab, #22c55e 14%, transparent); color: #16a34a; }
.ng-stat-del { background: color-mix(in oklab, #ef4444 14%, transparent); color: #dc2626; }

.ng-detail-panel {
  padding: 8px 12px;
  background: color-mix(in oklab, var(--color-base-content) 3%, var(--color-base-100));
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 6%, transparent);
}
.ng-detail-th {
  text-align: left; padding: 3px 6px; font-size: 10px; font-weight: 600;
  color: color-mix(in oklab, var(--color-base-content) 55%, transparent);
  background: var(--color-base-200);
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 8%, transparent);
}
.ng-detail-td {
  padding: 3px 6px;
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 6%, transparent);
}
.ng-detail-pre {
  margin: 0; padding: 8px; border-radius: 5px;
  background: var(--color-base-200);
  font-family: ui-monospace, monospace; font-size: 10.5px; line-height: 1.6;
  white-space: pre-wrap; word-break: break-all; max-height: 260px; overflow: auto;
}

/* ===== 底部双栏 / 代码 ===== */
.ng-bottom-split { height: 200px; display: flex; flex-direction: column; border-top: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent); background: var(--color-base-100); }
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
.ng-btn-mini { height: 20px; padding: 0 7px; font-size: 10.5px; }
.ng-btn-primary { border-color: var(--color-primary); background: var(--color-primary); color: var(--color-primary-content); }
.ng-btn-primary:hover:not(:disabled) { background: color-mix(in oklab, var(--color-primary) 85%, black); }
</style>
