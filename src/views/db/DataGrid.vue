<template>
  <div class="ng-root flex flex-col flex-1 min-h-0 overflow-hidden bg-base-100">
    <!-- ===== Navicat 风格工具栏 ===== -->
    <div class="ng-toolbar flex items-center gap-0.5 px-2 h-9 border-b border-base-content/10 bg-base-200/60 shrink-0 overflow-x-auto">
      <!-- 打开筛选 -->
      <button class="ng-tb-btn" :class="{ 'ng-tb-btn-on': filterOpen }" title="筛选 (Ctrl+F)" @click="toggleFilterOpen">
        <SvgIcon name="filter" size="14" />
      </button>
      <span class="ng-tb-sep"></span>
      <!-- 排序状态：有排序时可点击清除，无排序时仅作提示 -->
      <button v-if="sortColumn" class="ng-tb-btn ng-tb-btn-on" :title="`排序: ${sortColumn} ${sortDirection === 'asc' ? '升序' : '降序'}（点击清除排序）`" @click="clearSort">
        <SvgIcon name="arrowUp" v-if="sortDirection === 'asc'" size="14" />
        <SvgIcon name="arrowDown" v-else size="14" />
        <span class="max-w-[80px] truncate">{{ sortColumn }}</span>
      </button>
      <span v-else class="ng-tb-hint" title="点击列头可排序">未排序</span>
      <span class="ng-tb-sep"></span>
      <!-- 复制 -->
      <button class="ng-tb-btn" :disabled="!rows.length" title="复制选中单元格" @click="copySelection">
        <SvgIcon name="copy" size="14" />
      </button>
      <button class="ng-tb-btn" :disabled="!rows.length" title="复制整行为 JSON" @click="copyRowJson(selectedCell.row >= 0 ? selectedCell.row : 0)">
        <SvgIcon name="clipboard" size="14" />
      </button>
      <span class="ng-tb-sep"></span>
      <!-- 导出（多格式） -->
      <div class="ng-exportmenu-wrap relative">
        <button class="ng-tb-btn" :class="{ 'ng-tb-btn-on': exportMenuOpen }" :disabled="!rows.length" title="导出结果" @click="exportMenuOpen = !exportMenuOpen">
          <SvgIcon name="download" size="14" />
          <SvgIcon name="chevronDown" size="10" class="-ml-0.5 opacity-60" />
        </button>
        <div v-if="exportMenuOpen" class="absolute left-0 top-full mt-1 z-50 min-w-[190px] bg-base-100 border border-base-content/10 rounded-lg shadow-lg py-1" @click.stop>
          <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-base-content/40 border-b border-base-content/10 mb-1">
            导出 {{ exportScopeLabel }}
          </div>
          <button class="ng-menu-item" @click="doExport('csv')">
            <SvgIcon name="file" size="13" class="text-green-600" /> CSV <span class="ng-menu-hint">.csv</span>
          </button>
          <button class="ng-menu-item" @click="doExport('json')">
            <SvgIcon name="file" size="13" class="text-blue-600" /> JSON <span class="ng-menu-hint">.json</span>
          </button>
          <button class="ng-menu-item" @click="doExport('sql')">
            <SvgIcon name="file" size="13" class="text-purple-600" /> SQL INSERT <span class="ng-menu-hint">.sql</span>
          </button>
          <div class="border-t border-base-content/10 mt-1 pt-1">
            <label class="ng-menu-item cursor-pointer">
              <input type="checkbox" class="checkbox checkbox-xs" v-model="exportOnlyChecked" :disabled="checkedRows.size === 0" />
              <span :class="{ 'opacity-40': checkedRows.size === 0 }">仅导出勾选行 ({{ checkedRows.size }})</span>
            </label>
          </div>
        </div>
      </div>
      <span class="ng-tb-sep"></span>
      <!-- 列显隐 -->
      <div class="ng-colmenu-wrap relative">
        <button class="ng-tb-btn" :class="{ 'ng-tb-btn-on': colMenuOpen }" title="选择列" @click="colMenuOpen = !colMenuOpen">
          <SvgIcon name="grid" size="14" />
          <SvgIcon name="chevronDown" size="10" class="-ml-0.5 opacity-60" />
        </button>
        <div v-if="colMenuOpen" class="absolute left-0 top-full mt-1 z-50 min-w-[200px] max-h-[320px] overflow-y-auto bg-base-100 border border-base-content/10 rounded-lg shadow-lg py-1" @click.stop>
          <div class="flex items-center justify-between px-2.5 py-1 border-b border-base-content/10 mb-1">
            <span class="text-[11px] font-semibold text-base-content/60">显示列</span>
            <button class="text-[11px] text-primary hover:underline" @click="resetColumns">重置</button>
          </div>
          <label v-for="col in columns" :key="col" class="flex items-center gap-2 px-2.5 py-1 text-xs cursor-pointer hover:bg-base-200">
            <input type="checkbox" class="checkbox checkbox-xs" :checked="isColVisible(col)" @change="toggleColVisible(col)" />
            <span class="truncate">{{ col }}</span>
          </label>
        </div>
      </div>
      <!-- 未保存更改提示 -->
      <span v-if="hasUnsaved" class="ng-tb-badge-warn" title="有未保存的修改">
        <SvgIcon name="alertCircle" size="11" /> {{ dirtyCount }} 项未保存
      </span>
      <!-- 批量选中操作 -->
      <template v-if="checkedRows.size > 0">
        <span class="ng-tb-sep"></span>
        <span class="ng-tb-badge-info">已选 {{ checkedRows.size }} 行</span>
        <button class="ng-tb-btn ng-tb-btn-text" title="复制选中行为 JSON" @click="copyCheckedJson">
          <SvgIcon name="clipboard" size="14" /> 复制
        </button>
        <button v-if="!readonly" class="ng-tb-btn ng-tb-btn-text ng-tb-btn-danger" title="删除选中的行" @click="deleteCheckedRows">
          <SvgIcon name="trash" size="14" /> 删除选中
        </button>
        <button class="ng-tb-btn ng-tb-btn-text" title="取消选择" @click="clearChecked">
          <SvgIcon name="x" size="14" /> 取消
        </button>
      </template>
      <div class="flex-1"></div>
      <!-- 右侧：保存/撤销/新增/刷新 -->
      <button class="ng-tb-btn ng-tb-btn-text" :disabled="!hasUnsaved" title="保存所有更改" @click="saveAll">
        <SvgIcon name="save" size="14" /> 保存
      </button>
      <button class="ng-tb-btn ng-tb-btn-text" :disabled="!hasUnsaved" title="放弃所有更改" @click="discardAll">
        <SvgIcon name="undo" size="14" /> 撤销
      </button>
      <button v-if="!readonly" class="ng-tb-btn ng-tb-btn-text" title="新增行" @click="addNewRow">
        <SvgIcon name="plus" size="14" /> 新增
      </button>
      <button class="ng-tb-btn" :disabled="loading" title="刷新" @click="emit('refresh')">
        <SvgIcon name="refresh" size="14" :class="{ 'animate-spin': loading }" />
      </button>
    </div>

    <!-- ===== 筛选面板（可展开） ===== -->
    <FilterBar
      v-if="filterOpen"
      :columns="columns"
      :initial-conditions="activeFilterConditions"
      @apply="onFilterApply"
      @clear="onFilterClear"
    />

    <!-- ===== 结果网格 ===== -->
    <div class="flex-1 overflow-auto min-h-0 relative" ref="scrollRef">
      <div v-if="loading" class="absolute inset-0 flex items-center justify-center gap-2 text-base-content/60 text-xs bg-base-100/70 z-20">
        <span class="loading loading-spinner loading-sm"></span> 加载中...
      </div>
      <table v-if="visibleRows.length || newRowData" class="ng-table border-collapse w-max min-w-full" @contextmenu.prevent="onTableContext($event)">
        <thead>
          <tr>
            <!-- 批量勾选列（只读模式不显示） -->
            <th v-if="!readonly" class="ng-th ng-th-check sticky-left top">
              <input type="checkbox" class="checkbox checkbox-xs" :checked="allRowsChecked" :indeterminate="someRowsChecked" @click.stop @change="toggleCheckAll" title="全选本页" />
            </th>
            <!-- 行号列 -->
            <th class="ng-th ng-th-rownum sticky-left top">#</th>
            <th v-for="col in visibleColumns" :key="col"
                class="ng-th sticky top select-none"
                :class="{ 'ng-th-sorted': sortColumn === col }"
                :style="colWidthStyle(col)"
                :title="columnComments && columnComments[col] ? `${col}: ${columnComments[col]}` : col"
                @click.stop="toggleSort(col)">
              <div class="ng-th-inner">
                <!-- 第一行：字段名 + 主键钥匙 -->
                <div class="flex items-center gap-1 w-full">
                  <SvgIcon v-if="(primaryKeyColumns ?? []).includes(col)" name="key" size="10" class="text-warning shrink-0" />
                  <span class="font-semibold text-[11px] leading-4 flex-1 min-w-0 overflow-hidden text-ellipsis whitespace-nowrap"
                        :class="sortColumn === col ? 'text-primary' : ''">{{ col }}</span>
                  <span v-if="sortColumn === col" class="text-primary font-bold text-[9px] shrink-0">{{ sortDirection === 'asc' ? '▲' : '▼' }}</span>
                  <span v-else class="text-base-content/40 opacity-40 text-[10px] shrink-0">{{ sortDirection === 'asc' ? '⇅' : '⇅' }}</span>
                </div>
                <!-- 第二行：类型 -->
                <span v-if="columnTypes && columnTypes[col]" class="ng-th-type">{{ columnTypes[col] }}</span>
                <!-- 第三行：注释 -->
                <span v-if="columnComments && columnComments[col]" class="ng-th-comment" :title="columnComments[col]">{{ columnComments[col] }}</span>
                <!-- 列宽拖拽手柄 -->
                <span class="ng-col-resizer" :class="{ 'ng-col-resizing': resizingCol === col }" @click.stop @dblclick.stop="autoFitColumn(col)" @mousedown.stop.prevent="startResize($event, col)" title="拖拽调整列宽，双击自适应"></span>
              </div>
            </th>
            <th v-if="editableRows.length" class="ng-th ng-th-actions sticky top">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="(row, idx) in visibleRows" :key="`row-${idx}-${getRowHash(row)}`"
              class="ng-tr"
              :class="{
                'ng-tr-modified': isDirty(idx),
                'ng-tr-selected': selectedCell.row === idx,
                'ng-tr-checked': checkedRows.has(idx),
              }"
              @contextmenu.prevent="onRowContext($event, idx)">
            <td v-if="!readonly" class="ng-td ng-td-check">
              <input type="checkbox" class="checkbox checkbox-xs" :checked="checkedRows.has(idx)" @click.stop @change="toggleRowCheck(idx)" />
            </td>
            <td class="ng-td ng-td-rownum sticky-left" :class="{ 'text-warning font-bold': isDirty(idx) }">
              <span v-if="isDirty(idx)" title="已修改，未保存">*</span>
              <template v-else>{{ (page - 1) * pageSize + idx + 1 }}</template>
            </td>
            <td v-for="col in visibleColumns" :key="col"
                class="ng-td"
                :style="colWidthStyle(col)"
                :class="{
                  'ng-td-pk': (primaryKeyColumns ?? []).includes(col),
                  'ng-td-selected': selectedCell.row === idx && selectedCell.col === col,
                  'ng-td-newrow': newRowData,
                  'ng-td-invalid': editingCell.row === idx && editingCell.col === col && !!editingError,
                }"
                @click="selectCell(idx, col)"
                @dblclick="onCellDblClick(idx, col)"
                :title="editingCell.row === idx && editingCell.col === col && editingError ? editingError : String(getDisplayValue(idx, col) ?? 'NULL')">
              <template v-if="editingCell.row === idx && editingCell.col === col && !readonly">
                <input v-if="editingCell.isDatetime" v-model="editingValue" type="datetime-local"
                       class="ng-cell-input" @blur="finishEdit" @keydown.enter="finishEdit"
                       @keydown.escape="cancelEdit" @keydown.tab="handleEditTab($event, col)" />
                <textarea v-else-if="isComplexType(getDisplayValue(idx, col))" v-model="editingValue"
                          class="ng-cell-input ng-cell-textarea" @blur="finishEdit" @keydown.ctrl.enter="finishEdit"
                          @keydown.escape="cancelEdit"></textarea>
                <input v-else v-model="editingValue" class="ng-cell-input" @blur="finishEdit" @keydown.enter="finishEdit"
                       @keydown.escape="cancelEdit" @keydown.tab="handleEditTab($event, col)" />
              </template>
              <template v-else>
                <span v-if="getDisplayValue(idx, col) === null || getDisplayValue(idx, col) === undefined" class="ng-null">NULL</span>
                <span v-else class="ng-val">{{ formatValue(getDisplayValue(idx, col)) }}</span>
              </template>
            </td>
            <td v-if="editableRows.length" class="ng-td ng-td-actions">
              <button class="ng-tb-btn" title="删除此行" @click.stop="confirmDeleteRow(row, idx)">
                <SvgIcon name="trash" size="13" />
              </button>
            </td>
          </tr>

          <!-- 新增行 -->
          <tr v-if="newRowData" class="ng-tr ng-tr-new">
            <td v-if="!readonly" class="ng-td ng-td-check"></td>
            <td class="ng-td ng-td-rownum text-success font-bold">+</td>
            <td v-for="col in visibleColumns" :key="col" class="ng-td ng-td-newrow" :style="colWidthStyle(col)" @dblclick="startNewEdit(col)">
              <template v-if="editingCell.row === -1 && editingCell.col === col && !readonly">
                <input v-if="!isComplexType(newRowData[col])" v-model="editingValue" class="ng-cell-input"
                       @blur="finishNewEdit" @keydown.enter="finishNewEdit" @keydown.escape="cancelNewEdit" @keydown.tab="handleEditTab($event, col)" />
                <textarea v-else v-model="editingValue" class="ng-cell-input ng-cell-textarea"
                          @blur="finishNewEdit" @keydown.ctrl.enter="finishNewEdit" @keydown.escape="cancelNewEdit"></textarea>
              </template>
              <template v-else>
                <span v-if="newRowData[col] === null || newRowData[col] === undefined" class="ng-null">NULL</span>
                <span v-else class="ng-val">{{ formatValue(newRowData[col]) }}</span>
              </template>
            </td>
            <td v-if="newRowData" class="ng-td ng-td-actions">
              <button class="ng-tb-btn" title="保存新行" @click.stop="saveNewRow"><SvgIcon name="save" size="13" /></button>
              <button class="ng-tb-btn" title="取消新增" @click.stop="cancelNewRow"><SvgIcon name="x" size="13" /></button>
            </td>
          </tr>
          <!-- Navicat 风格：数据不满一屏时补占位行，让网格线延伸到视口底部 -->
          <tr v-for="n in fillerRowCount" :key="`filler-${n}`" class="ng-tr ng-tr-filler" aria-hidden="true">
            <td v-if="!readonly" class="ng-td ng-td-check"></td>
            <td class="ng-td ng-td-rownum sticky-left"></td>
            <td v-for="col in visibleColumns" :key="`f-${col}`" class="ng-td"></td>
            <td v-if="editableRows.length" class="ng-td"></td>
          </tr>
        </tbody>
      </table>

      <!-- 空状态 -->
      <div v-else-if="!loading" class="flex flex-col items-center justify-center py-12 text-base-content/50 gap-3">
        <div class="w-12 h-12 rounded-xl bg-base-200 border border-base-content/10 flex items-center justify-center">
          <SvgIcon name="grid" size="24" stroke-width="1.5" class="text-base-content/30" />
        </div>
        <p class="m-0 text-xs">暂无数据</p>
      </div>
    </div>

    <!-- ===== 底部状态栏（Navicat 分页条） ===== -->
    <div v-if="(props.paginated ?? true)" class="ng-statusbar flex items-center gap-2 px-3 h-8 border-t border-base-content/10 bg-base-200/60 shrink-0 text-[11px] text-base-content/60">
      <span v-if="rows.length > 0" class="tabular-nums">
        共 <b class="text-base-content/80">{{ total }}</b> 条 · 显示 {{ (page - 1) * pageSize + 1 }}-{{ Math.min(page * pageSize, total) }}
      </span>
      <span v-else class="text-base-content/40">无记录</span>
      <div class="flex-1"></div>
      <template v-if="total > pageSize">
        <span>每页</span>
        <select v-model.number="localPageSize" class="ng-select" @change="onPageSizeChange">
          <option :value="50">50</option>
          <option :value="100">100</option>
          <option :value="200">200</option>
          <option :value="500">500</option>
        </select>
        <span class="ng-tb-sep"></span>
        <button class="ng-tb-btn" :disabled="page <= 1" title="首页" @click="gotoPage(1)">
          <SvgIcon name="chevronLeft" size="12" /><SvgIcon name="chevronLeft" size="12" class="-ml-2.5" />
        </button>
        <button class="ng-tb-btn" :disabled="page <= 1" title="上一页" @click="gotoPage(page - 1)">
          <SvgIcon name="chevronLeft" size="12" />
        </button>
        <span class="tabular-nums">
          <input v-model.number="jumpPageInput" class="ng-jump-input" @keydown.enter="gotoPage(Number(jumpPageInput))" />
          <span class="mx-1">/ {{ totalPages }}</span>
        </span>
        <button class="ng-tb-btn" :disabled="page >= totalPages" title="下一页" @click="gotoPage(page + 1)">
          <SvgIcon name="chevronRight" size="12" />
        </button>
        <button class="ng-tb-btn" :disabled="page >= totalPages" title="末页" @click="gotoPage(totalPages)">
          <SvgIcon name="chevronRight" size="12" /><SvgIcon name="chevronRight" size="12" class="-ml-2.5" />
        </button>
      </template>
      <span v-if="lastExecTime != null" class="ml-2 tabular-nums text-base-content/40" title="上次查询耗时">{{ lastExecTime }}ms</span>
    </div>

    <!-- 单元格查看器：长文本/JSON 的全文明读与编辑 -->
    <Teleport to="body">
      <div v-if="viewer.show" class="fixed inset-0 z-[9999] flex items-center justify-center bg-black/40 p-6" @click.self="closeViewer">
        <div class="ng-viewer flex flex-col bg-base-100 rounded-lg shadow-2xl w-[720px] max-w-[92vw] max-h-[80vh]">
          <div class="flex items-center gap-2 px-4 h-10 border-b border-base-content/10 shrink-0">
            <SvgIcon name="file" size="14" class="text-primary" />
            <span class="text-[13px] font-semibold truncate">{{ viewer.col }}</span>
            <span class="text-[11px] text-base-content/45">{{ viewer.value.length }} 字符</span>
            <div class="flex-1"></div>
            <button class="ng-tb-btn" title="复制全文" @click="copyViewerValue"><SvgIcon name="copy" size="14" /></button>
            <button class="ng-tb-btn" title="关闭 (Esc)" @click="closeViewer"><SvgIcon name="x" size="14" /></button>
          </div>
          <textarea
            v-model="viewer.value"
            class="ng-viewer-body flex-1 min-h-0 w-full p-3 font-mono text-[12px] leading-relaxed bg-base-100 border-0 outline-none resize-none"
            :readonly="readonly"
            spellcheck="false"></textarea>
          <div v-if="!readonly" class="flex items-center justify-end gap-2 px-4 h-11 border-t border-base-content/10 shrink-0">
            <span class="flex-1 text-[11px] text-base-content/45">双击短内容单元格可直接行内编辑；此处适合改长文本</span>
            <button class="ng-btn-plain" @click="closeViewer">取消</button>
            <button class="ng-btn-primary-sm" @click="applyViewerValue">应用</button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- 右键菜单 -->
    <Teleport to="body">
      <div v-if="contextMenu.visible" class="fixed z-[9999] bg-base-100 border border-base-content/10 rounded-lg shadow-lg p-1 min-w-[180px]"
           :style="{ top: contextMenu.y + 'px', left: contextMenu.x + 'px' }" @click.stop>
        <div v-for="(item, i) in contextMenu.items" :key="i"
             class="flex items-center gap-2 px-3 py-1.5 text-xs text-base-content rounded-md cursor-pointer transition-colors hover:bg-base-200"
             @click="item.action()">
          <span v-html="item.icon"></span>
          <span>{{ item.label }}</span>
        </div>
      </div>
    </Teleport>
    <div v-if="contextMenu.visible" class="fixed inset-0 z-[9998]" @click="closeContextMenu"></div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, nextTick, watch, onMounted, onBeforeUnmount } from 'vue'
import { useToast } from '../../composables/useToast'
import FilterBar, { type FilterCondition } from './FilterBar.vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'

const props = withDefaults(defineProps<{
  rows: Record<string, unknown>[]
  total: number
  page: number
  pageSize: number
  loading: boolean
  primaryKeyColumns?: string[]
  columnComments?: Record<string, string>
  /** 字段名 -> 类型（如 int(11)），列头第二行展示 */
  columnTypes?: Record<string, string>
  sortColumn?: string | null
  sortDirection?: 'asc' | 'desc'
  paginated?: boolean
  /** 只读模式（SQL 查询结果）：禁用编辑/新增/删除，无 dirty 状态 */
  readonly?: boolean
  title?: string
  /** 列宽持久化的唯一标识（建议传 连接|库|表）；缺省回退到 title */
  storageKey?: string
}>(), {
  primaryKeyColumns: undefined,
  columnComments: undefined,
  columnTypes: undefined,
  sortColumn: null,
  sortDirection: 'asc',
  paginated: true,
  readonly: false,
  title: '',
  storageKey: '',
})

const emit = defineEmits<{
  'prev-page': []
  'next-page': []
  'page-size-change': [size: number]
  'jump-page': [page: number]
  'filter': [conditions: FilterCondition[]]
  'filter-clear': []
  'update-row': [index: number, oldRow: Record<string, unknown>, newRow: Record<string, unknown>]
  'insert-row': [row: Record<string, unknown>]
  'delete-row': [row: Record<string, unknown>, index: number]
  /** 批量删除：父级需弹一次确认后逐行执行 */
  'delete-rows': [rows: Record<string, unknown>[]]
  'refresh': []
  'batch-update': [updates: Array<{ oldRow: Record<string, unknown>; newRow: Record<string, unknown> }>]
  'sort': [column: string, direction: 'asc' | 'desc']
}>()

const toast = useToast()

// ============ 新增行数据（必须在 columns computed 之前声明） ============
// columns 在 rows 为空时会读 newRowData 推导列名；watch(columns, ...) 会立即求值它，
// 若声明在后面就会撞 <script setup> 的 TDZ：
// "Cannot access 'newRowData' before initialization"
const newRowData = ref<Record<string, unknown> | null>(null)

// ============ 列定义 ============
const columns = computed(() => {
  const keySet = new Set<string>()
  if (props.rows.length > 0) {
    for (const row of props.rows) {
      for (const key of Object.keys(row)) {keySet.add(key)}
    }
  } else if (newRowData.value) {
    for (const key of Object.keys(newRowData.value)) {keySet.add(key)}
  }
  return [...keySet]
})

// 列显隐（Navicat「选择列」）
const hiddenCols = ref(new Set<string>())
const colMenuOpen = ref(false)
const isColVisible = (col: string) => !hiddenCols.value.has(col)
function toggleColVisible(col: string) {
  const s = new Set(hiddenCols.value)
  if (s.has(col)) {s.delete(col)} else {s.add(col)}
  hiddenCols.value = s
}
function resetColumns() { hiddenCols.value = new Set() }
const visibleColumns = computed(() => columns.value.filter(c => !hiddenCols.value.has(c)))
const visibleRows = computed(() => {
  if (!hiddenCols.value.size) {return props.rows}
  return props.rows.map(row => {
    const out: Record<string, unknown> = {}
    for (const k of Object.keys(row)) {
      if (!hiddenCols.value.has(k)) {out[k] = row[k]}
    }
    return out
  })
})

const totalPages = computed(() => Math.max(1, Math.ceil(props.total / props.pageSize)))

// ============ 分页 ============
const localPageSize = ref(props.pageSize)
watch(() => props.pageSize, (val) => { localPageSize.value = val })
const jumpPageInput = ref(props.page)
watch(() => props.page, (val) => { jumpPageInput.value = val })
const lastExecTime = ref<number | null>(null)

function clearDirty() {
  dirtyRows.value.clear()
  originalRows.value.clear()
  localEdits.value.clear()
}
function gotoPage(p: number) {
  if (!Number.isFinite(p) || p < 1 || p > totalPages.value) {
    toast.warning(`页码范围: 1-${totalPages.value}`)
    jumpPageInput.value = props.page
    return
  }
  if (p === props.page) {return}
  clearDirty()
  emit('jump-page', p)
}
function onPageSizeChange() {
  clearDirty()
  emit('page-size-change', localPageSize.value)
}

// ============ 筛选 ============
const filterOpen = ref(false)
const activeFilterConditions = ref<FilterCondition[]>([])
function toggleFilterOpen() {
  filterOpen.value = !filterOpen.value
  if (!filterOpen.value && activeFilterConditions.value.length > 0) {
    onFilterClear()
  }
}
function onFilterApply(conditions: FilterCondition[]) {
  activeFilterConditions.value = conditions
  filterOpen.value = false
  emit('filter', conditions)
}
function onFilterClear() {
  activeFilterConditions.value = []
  emit('filter-clear')
}

// ============ 排序 ============
function toggleSort(col: string) {
  if (props.sortColumn === col) {
    emit('sort', col, props.sortDirection === 'asc' ? 'desc' : 'asc')
  } else {
    emit('sort', col, 'asc')
  }
}
/** 清除排序：传空列名通知父级取消 ORDER BY */
function clearSort() {
  emit('sort', '', 'asc')
}

// ============ 单元格选中（复制用） ============
const selectedCell = ref<{ row: number; col: string }>({ row: -1, col: '' })
function selectCell(row: number, col: string) {
  selectedCell.value = { row, col }
}

// ============ 行勾选（批量操作） ============
const checkedRows = ref(new Set<number>())
const allRowsChecked = computed(() =>
  visibleRows.value.length > 0 && checkedRows.value.size === visibleRows.value.length
)
const someRowsChecked = computed(() =>
  checkedRows.value.size > 0 && checkedRows.value.size < visibleRows.value.length
)
function toggleRowCheck(idx: number) {
  const next = new Set(checkedRows.value)
  if (next.has(idx)) {next.delete(idx)} else {next.add(idx)}
  checkedRows.value = next
}
function toggleCheckAll() {
  checkedRows.value = allRowsChecked.value
    ? new Set()
    : new Set(visibleRows.value.map((_, i) => i))
}
function clearChecked() { checkedRows.value = new Set() }
const exportMenuOpen = ref(false)
const exportOnlyChecked = ref(false)

/** 勾选行的原始数据（按当前页顺序） */
const checkedRowData = computed(() =>
  [...checkedRows.value].sort((a, b) => a - b).map(i => visibleRows.value[i]).filter(Boolean)
)
async function copyCheckedJson() {
  const data = checkedRowData.value
  if (!data.length) {return}
  try {
    await navigator.clipboard.writeText(JSON.stringify(data, null, 2))
    toast.success(`已复制 ${data.length} 行 JSON`)
  } catch { toast.error('复制失败') }
}
function deleteCheckedRows() {
  const data = checkedRowData.value
  if (!data.length) {return}
  emit('delete-rows', data)
}

/** 行数据变化（翻页/刷新）后勾选会串位，必须清空 */
watch(() => props.rows, () => { checkedRows.value = new Set() })
// 翻页同理
watch(() => props.page, () => { checkedRows.value = new Set() })

// ============ 列宽拖拽 / 双击自适应 ============
const MIN_COL_WIDTH = 60
const colWidths = ref<Record<string, number>>({})
const resizingCol = ref<string | null>(null)

/** 列宽优先取用户设置，其次由内容自适应（CSS 默认） */
function colWidthStyle(col: string): Record<string, string> {
  const w = colWidths.value[col]
  return w ? { width: `${w}px`, minWidth: `${w}px`, maxWidth: `${w}px` } : {}
}

const colWidthKey = computed(() => props.storageKey || props.title || '')
function persistColWidths() {
  if (props.readonly || !colWidthKey.value) {return}
  try {
    localStorage.setItem(`db.grid.colWidths.${colWidthKey.value}`, JSON.stringify(colWidths.value))
  } catch { /* 隐私模式下 localStorage 不可用，忽略 */ }
}
function restoreColWidths() {
  colWidths.value = {}
  if (props.readonly || !colWidthKey.value) {return}
  try {
    const raw = localStorage.getItem(`db.grid.colWidths.${colWidthKey.value}`)
    colWidths.value = raw ? JSON.parse(raw) : {}
  } catch { colWidths.value = {} }
}
// 换表/换连接要重新读取各自的列宽（不能用 title，会跨连接冲突）
watch(colWidthKey, restoreColWidths, { immediate: true })
// 列集合变化（换表/隐藏列）时丢弃不再存在的列宽
watch(columns, (cols) => {
  const next: Record<string, number> = {}
  for (const [k, v] of Object.entries(colWidths.value)) {
    if (cols.includes(k)) {next[k] = v}
  }
  colWidths.value = next
})

let resizeStartX = 0
let resizeStartW = 0
function startResize(e: MouseEvent, col: string) {
  const th = (e.target as HTMLElement).closest('th')
  if (!th) {return}
  resizingCol.value = col
  resizeStartX = e.clientX
  resizeStartW = th.getBoundingClientRect().width
  // 拖动时用 rAF 节流：mousemove 频率可达 100+/秒，逐次写响应式会重渲整表
  let raf = 0
  let pendingW = resizeStartW
  const onMove = (ev: MouseEvent) => {
    pendingW = Math.max(MIN_COL_WIDTH, Math.round(resizeStartW + ev.clientX - resizeStartX))
    if (raf) {return}
    raf = requestAnimationFrame(() => {
      raf = 0
      colWidths.value = { ...colWidths.value, [col]: pendingW }
    })
  }
  const onUp = () => {
    if (raf) { cancelAnimationFrame(raf); raf = 0 }
    colWidths.value = { ...colWidths.value, [col]: pendingW }
    resizingCol.value = null
    persistColWidths()
    window.removeEventListener('mousemove', onMove)
    window.removeEventListener('mouseup', onUp)
    document.body.style.cursor = ''
    document.body.style.userSelect = ''
  }
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
  document.body.style.cursor = 'col-resize'
  document.body.style.userSelect = 'none'
}

/** 双击手柄：按列内容（表头/类型/注释/单元格）实测最大宽度自适应 */
function autoFitColumn(col: string) {
  const th = [...document.querySelectorAll('.ng-th')].find(el => el.textContent?.includes(col))
  if (!th) {return}
  const colIdx = visibleColumns.value.indexOf(col)
  if (colIdx < 0) {return}
  // 用 canvas 量文本宽度，避免逐格插入 DOM
  const canvas = document.createElement('canvas')
  const ctx = canvas.getContext('2d')
  if (!ctx) {return}
  const measure = (text: string, font: string) => {
    ctx.font = font
    return ctx.measureText(text).width
  }
  let max = Math.max(
    measure(col, '600 11px ui-monospace, monospace'),
    measure(props.columnTypes?.[col] || '', '9px ui-monospace, monospace'),
    measure(props.columnComments?.[col] || '', '9px system-ui, sans-serif'),
  )
  // 只量前 200 行，避免大结果集卡顿
  for (const row of visibleRows.value.slice(0, 200)) {
    max = Math.max(max, measure(formatValue(row[col]), '12px ui-monospace, monospace'))
  }
  const w = Math.max(MIN_COL_WIDTH, Math.min(520, Math.ceil(max) + 22))
  colWidths.value = { ...colWidths.value, [col]: w }
  persistColWidths()
}

// ============ Dirty 跟踪 ============
const dirtyRows = ref(new Set<number>())
const originalRows = ref(new Map<number, Record<string, unknown>>())
const localEdits = ref(new Map<number, Record<string, unknown>>())
const hasUnsaved = computed(() => dirtyRows.value.size > 0 || newRowData.value !== null)
const dirtyCount = computed(() => dirtyRows.value.size + (newRowData.value ? 1 : 0))
const editableRows = computed(() => (props.readonly ? [] : [1]))

function getDisplayValue(rowIdx: number, col: string): unknown {
  const edit = localEdits.value.get(rowIdx)
  if (edit && col in edit) {return edit[col]}
  return props.rows[rowIdx]?.[col]
}
function isDirty(idx: number) { return !props.readonly && dirtyRows.value.has(idx) }

// ============ 单元格编辑 ============
const editingCell = ref<{ row: number; col: string; isDatetime: boolean }>({ row: -1, col: '', isDatetime: false })
const editingValue = ref('')
const editingOriginal = ref<unknown>(null)
/** 编辑过程中的校验提示（按字段类型校验，非法时阻止提交） */
const editingError = ref('')

function isDatetimeValue(val: unknown): boolean {
  if (val instanceof Date && !isNaN(val.getTime())) {return true}
  if (typeof val === 'string' && /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/.test(val)) {return true}
  return false
}
function toDatetimeLocal(val: unknown): string {
  const d = val instanceof Date ? val : new Date(val as string)
  if (isNaN(d.getTime())) {return ''}
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`
}
function fromDatetimeLocal(input: string, originalValue: unknown): unknown {
  if (!input) {return null}
  const d = new Date(input)
  if (isNaN(d.getTime())) {return input}
  if (originalValue instanceof Date) {return d}
  return d
}
function valueChanged(newVal: unknown, oldVal: unknown): boolean {
  if (newVal === oldVal) {return false}
  if (newVal === null && oldVal === undefined) {return false}
  if (newVal === undefined && oldVal === null) {return false}
  if (newVal === '' && (oldVal === null || oldVal === undefined)) {return false}
  if ((newVal === null || newVal === undefined || newVal === '') && oldVal === '') {return false}
  if (newVal instanceof Date && oldVal instanceof Date) {return newVal.getTime() !== oldVal.getTime()}
  if (typeof newVal === 'number' && typeof oldVal === 'number') {return newVal !== oldVal}
  if (typeof newVal === 'boolean' && typeof oldVal === 'boolean') {return newVal !== oldVal}
  return String(newVal) !== String(oldVal)
}

function startEdit(idx: number, col: string) {
  const val = getDisplayValue(idx, col)
  const isDt = isDatetimeValue(val)
  editingCell.value = { row: idx, col, isDatetime: isDt }
  editingValue.value = isDt ? toDatetimeLocal(val) : (val === null || val === undefined ? '' : formatValue(val))
  editingOriginal.value = val
  editingError.value = ''
  nextTick(() => {
    const el = document.querySelector('.ng-cell-input') as HTMLInputElement | null
    el?.focus()
    if (el && !isDt) {el.select()}
  })
}

function finishEdit() {
  const { row, col, isDatetime } = editingCell.value
  if (row < 0 || !col) {return}
  // 类型校验不通过则不提交（保留编辑态，用户可继续改或按 Esc 放弃）
  if (!isDatetime && !validateEditing()) {return}
  const oldRow = props.rows[row]
  const originalValue = editingOriginal.value ?? oldRow?.[col]
  let parsedValue: unknown
  if (isDatetime) {
    parsedValue = fromDatetimeLocal(editingValue.value, originalValue)
  } else {
    parsedValue = parseCellValue(editingValue.value, originalValue)
  }
  if (valueChanged(parsedValue, originalValue)) {
    if (!originalRows.value.has(row)) {
      originalRows.value.set(row, JSON.parse(JSON.stringify(oldRow)))
    }
    const edit = localEdits.value.get(row) || { ...oldRow }
    edit[col] = parsedValue
    localEdits.value.set(row, edit)
    dirtyRows.value.add(row)
  } else {
    const edit = localEdits.value.get(row)
    if (edit) {
      delete edit[col]
      if (Object.keys(edit).length === 0) {
        localEdits.value.delete(row)
        dirtyRows.value.delete(row)
        originalRows.value.delete(row)
      }
    }
  }
  editingCell.value = { row: -1, col: '', isDatetime: false }
  editingOriginal.value = null
}

function cancelEdit() {
  editingCell.value = { row: -1, col: '', isDatetime: false }
  editingOriginal.value = null
  editingError.value = ''
}

function handleEditTab(event: KeyboardEvent, currentCol: string) {
  event.preventDefault()
  const colIdx = columns.value.indexOf(currentCol)
  if (colIdx < 0) {return}
  const currentRow = editingCell.value.row
  const nextColIdx = event.shiftKey
    ? (colIdx - 1 + columns.value.length) % columns.value.length
    : (colIdx + 1) % columns.value.length
  finishEdit()
  if (nextColIdx !== 0 || event.shiftKey) {startEdit(currentRow, columns.value[nextColIdx])}
}

function isComplexType(val: unknown): boolean {
  if (val === null || val === undefined) {return false}
  if (val instanceof Date) {return false}
  if (typeof val === 'object') {return true}
  if (typeof val === 'string') {
    try {
      const parsed = JSON.parse(val)
      if (typeof parsed === 'boolean' || typeof parsed === 'number' || parsed === null) {return false}
      if (typeof parsed === 'object') {return true}
    } catch { /* not JSON */ }
  }
  if (typeof val === 'string' && val.includes('\n')) {return true}
  if (typeof val === 'string' && val.length > 200) {return true}
  return false
}

function parseCellValue(input: string, originalValue: unknown): unknown {
  if (input === '' || input.toLowerCase() === 'null') {return null}
  if (originalValue instanceof Date) {
    const d = new Date(input)
    return isNaN(d.getTime()) ? input : d
  }
  if (typeof originalValue === 'number') {
    if (input.toLowerCase() === 'true' || input === '1') {return 1}
    if (input.toLowerCase() === 'false' || input === '0') {return 0}
    const num = Number(input)
    return isNaN(num) ? input : num
  }
  if (typeof originalValue === 'boolean') {
    return input.toLowerCase() === 'true' || input === '1'
  }
  if (typeof originalValue === 'object' && originalValue !== null) {
    try { return JSON.parse(input) } catch { return input }
  }
  return input
}

// ============ 新增行 ============

/** 网格滚动容器（模板 ref），用于测视口高度算占位行数 */
const scrollRef = ref<HTMLElement | null>(null)

/**
 * Navicat 风格占位行：数据不满一屏时在末尾补空行，
 * 让网格的横竖分隔线延伸到视口底部，而不是留一片空白。
 * 声明位置必须在 newRowData 之后，否则撞上 <script setup> 的 TDZ。
 */
const ROW_HEIGHT = 22
const viewportHeight = ref(400)
const fillerRowCount = computed(() => {
  const dataRows = visibleRows.value.length + (newRowData.value ? 1 : 0)
  if (dataRows === 0) {return 0}
  const remain = Math.floor((viewportHeight.value - 120) / ROW_HEIGHT) - dataRows
  return Math.max(0, Math.min(60, remain))
})
let gridResizeObserver: ResizeObserver | null = null
onMounted(() => {
  const el = scrollRef.value
  if (el && typeof ResizeObserver !== 'undefined') {
    gridResizeObserver = new ResizeObserver((entries) => {
      const h = entries[0]?.contentRect.height
      if (h) {viewportHeight.value = h}
    })
    gridResizeObserver.observe(el)
  }
})
onBeforeUnmount(() => { gridResizeObserver?.disconnect(); gridResizeObserver = null })

function addNewRow() {
  if (newRowData.value) {
    toast.warning('请先保存或取消当前新增行')
    return
  }
  if (columns.value.length === 0) {
    toast.info('无可用列，无法新增')
    return
  }
  const emptyRow: Record<string, unknown> = {}
  for (const col of columns.value) {emptyRow[col] = null}
  newRowData.value = emptyRow
}

function startNewEdit(col: string) {
  if (!newRowData.value) {return}
  editingCell.value = { row: -1, col, isDatetime: false }
  const val = newRowData.value[col]
  editingValue.value = val === null || val === undefined ? '' : String(val)
  nextTick(() => {
    const el = document.querySelector('.ng-cell-input') as HTMLInputElement | null
    el?.focus()
  })
}

function finishNewEdit() {
  const { col } = editingCell.value
  if (!col || !newRowData.value) {return}
  newRowData.value[col] = parseCellValue(editingValue.value, newRowData.value[col])
  editingCell.value = { row: -1, col: '', isDatetime: false }
}
function cancelNewEdit() {
  editingCell.value = { row: -1, col: '', isDatetime: false }
}
function saveNewRow() {
  if (!newRowData.value) {return}
  emit('insert-row', { ...newRowData.value })
  newRowData.value = null
  editingCell.value = { row: -1, col: '', isDatetime: false }
}
function cancelNewRow() {
  newRowData.value = null
  editingCell.value = { row: -1, col: '', isDatetime: false }
}

// ============ 保存 / 撤销 ============
function saveAll() {
  const toSave: number[] = []
  dirtyRows.value.forEach(idx => toSave.push(idx))
  toSave.sort((a, b) => a - b)
  const updates: Array<{ oldRow: Record<string, unknown>; newRow: Record<string, unknown> }> = []
  for (const idx of toSave) {
    const original = originalRows.value.get(idx)
    const edit = localEdits.value.get(idx)
    if (edit && original) {
      const hasChanges = Object.keys(edit).some(key => valueChanged(edit[key], original[key]))
      if (hasChanges) {updates.push({ oldRow: { ...original }, newRow: { ...edit } })}
    }
  }
  if (updates.length > 0) {
    emit('batch-update', updates)
  } else {
    toast.info('没有需要保存的修改')
  }
  clearDirty()
}
function discardAll() {
  clearDirty()
  newRowData.value = null
  toast.info('已取消所有更改')
}

// ============ 删除 ============
function confirmDeleteRow(row: Record<string, unknown>, idx: number) {
  emit('delete-row', row, idx)
}

// ============ 单元格查看器（长文本） ============
const viewer = ref<{ show: boolean; col: string; row: number; value: string }>({ show: false, col: '', row: -1, value: '' })
function openViewer(rowIdx: number, col: string) {
  viewer.value = { show: true, col, row: rowIdx, value: formatValue(getDisplayValue(rowIdx, col)) }
}
function closeViewer() { viewer.value.show = false }

/**
 * 双击单元格的分流：
 * - 内容较长（>60 字符）或含换行、JSON 等复杂类型 → 打开查看器（格子里编辑体验差）
 * - 普通短值 → 直接进入行内编辑
 * - 只读模式 → 一律打开查看器（便于复制全文）
 */
function onCellDblClick(idx: number, col: string) {
  const raw = getDisplayValue(idx, col)
  const text = raw === null || raw === undefined ? '' : formatValue(raw)
  const isLong = text.length > 60 || text.includes('\n') || isComplexType(raw)
  if (props.readonly || isLong) {
    openViewer(idx, col)
    return
  }
  startEdit(idx, col)
}
async function copyViewerValue() {
  try {
    await navigator.clipboard.writeText(viewer.value.value)
    toast.success('已复制全文')
  } catch { toast.error('复制失败') }
}
/** 查看器内编辑后写回（只读模式不允许）；同样要过类型校验，避免绕过行内校验 */
function applyViewerValue() {
  const { row, col, value } = viewer.value
  if (row < 0 || !col) {return}
  const oldRow = props.rows[row]
  if (!oldRow) {return}
  const err = validateCell(col, value)
  if (err) { toast.error(err); return }
  const parsed = parseCellValue(value, oldRow[col])
  if (!valueChanged(parsed, oldRow[col])) {closeViewer(); return}
  const edit = { ...(localEdits.value.get(row) || { ...oldRow }), [col]: parsed }
  localEdits.value.set(row, edit)
  dirtyRows.value.add(row)
  if (!originalRows.value.has(row)) {originalRows.value.set(row, { ...oldRow })}
  closeViewer()
  toast.success('已修改，点击「保存」提交')
}

// ============ 单元格类型校验 ============
/** 从列类型推断校验规则 */
function validateCell(col: string, raw: string): string | null {
  const t = (props.columnTypes?.[col] || '').toLowerCase()
  const isPk = (props.primaryKeyColumns ?? []).includes(col)
  // 主键不允许改成空（必须在空值早退之前判断，否则这条永远不生效）
  if (isPk && raw.trim() === '') {return `${col} 是主键，不能为空`}
  if (raw === '') {return null}
  // 数值类
  if (/(int|decimal|numeric|float|double|real|serial)/.test(t)) {
    if (!/^-?\d+(\.\d+)?$/.test(raw.trim())) {
      return `${col} 需要数值类型（${props.columnTypes?.[col]}）`
    }
  }
  // 日期类（datetime-local 输入已由浏览器约束，这里兜底 text 输入）
  if (/^(date|datetime|timestamp)/.test(t) && !/^\d{4}-\d{2}-\d{2}/.test(raw.trim())) {
    return `${col} 需要日期格式（${props.columnTypes?.[col]}）`
  }
  // 长度限制：varchar(N) / char(N)
  const m = t.match(/^(?:var)?char\((\d+)\)/)
  if (m) {
    const max = Number(m[1])
    if (raw.length > max) {return `${col} 超出长度限制（最多 ${max} 字符，当前 ${raw.length}）`}
  }
  return null
}

/** 编辑提交前的校验，返回是否允许通过 */
function validateEditing(): boolean {
  const { row, col } = editingCell.value
  if (!col || row < 0) {return true}
  const err = validateCell(col, editingValue.value ?? '')
  if (err) {editingError.value = err; return false}
  editingError.value = ''
  return true
}

// ============ 复制 / 导出 ============
async function copySelection() {
  const { row, col } = selectedCell.value
  if (row < 0 || !col) {
    toast.info('请先点击选中一个单元格')
    return
  }
  const val = formatValue(getDisplayValue(row, col))
  try {
    await navigator.clipboard.writeText(val)
    toast.success('已复制单元格')
  } catch {
    toast.error('复制失败')
  }
}
async function copyRowJson(idx: number) {
  const row = props.rows[idx]
  if (!row) {return}
  try {
    await navigator.clipboard.writeText(JSON.stringify(row, null, 2))
    toast.success('已复制整行 JSON')
  } catch {
    toast.error('复制失败')
  }
}
// ============ 导出（CSV / JSON / SQL INSERT） ============
function downloadBlob(content: string, filename: string, mime: string, bom = false) {
  const blob = new Blob([bom ? '\uFEFF' + content : content], { type: mime })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = filename
  a.click()
  URL.revokeObjectURL(url)
}

/** 导出目标行：勾选「仅导出勾选行」且有勾选时用勾选行，否则用当前页全部 */
const exportRows = computed(() => {
  if (exportOnlyChecked.value && checkedRows.value.size > 0) {return checkedRowData.value}
  return visibleRows.value
})
const exportScopeLabel = computed(() =>
  exportOnlyChecked.value && checkedRows.value.size > 0
    ? `勾选 ${exportRows.value.length} 行`
    : `当前页 ${exportRows.value.length} 行`
)

function toCsv(): string {
  const cols = visibleColumns.value
  const escape = (v: unknown) => {
    const s = formatValue(v)
    return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s
  }
  const lines = [cols.join(',')]
  for (const row of exportRows.value) {
    lines.push(cols.map(c => escape(row[c])).join(','))
  }
  return lines.join('\r\n')
}

function toJson(): string {
  const data = exportRows.value.map(row => {
    const out: Record<string, unknown> = {}
    for (const c of visibleColumns.value) {out[c] = row[c] ?? null}
    return out
  })
  return JSON.stringify(data, null, 2)
}

/** SQL 标识符转义：反引号需翻倍，否则含反引号的库名/表名/列名会破坏语句 */
function quoteIdent(name: string): string {
  return '`' + name.replace(/`/g, '``') + '`'
}

/** 生成可执行的 INSERT 语句；NULL 用 NULL 关键字，字符串转义单引号 */
function toSqlInsert(): string {
  const table = props.title || 'table_name'
  const cols = visibleColumns.value
  const colList = cols.map(quoteIdent).join(', ')
  const lit = (v: unknown): string => {
    if (v === null || v === undefined) {return 'NULL'}
    if (typeof v === 'number') {return String(v)}
    if (typeof v === 'boolean') {return v ? '1' : '0'}
    if (typeof v === 'object') {return `'${JSON.stringify(v).replace(/'/g, "''")}'`}
    return `'${String(v).replace(/'/g, "''")}'`
  }
  const lines = [
    `-- 由 SuperTool 导出，共 ${exportRows.value.length} 行`,
    `-- 表：${table}    时间：${new Date().toLocaleString()}`,
    '',
  ]
  for (const row of exportRows.value) {
    const vals = cols.map(c => lit(row[c])).join(', ')
    lines.push(`INSERT INTO ${quoteIdent(table)} (${colList}) VALUES (${vals});`)
  }
  return lines.join('\n')
}

function doExport(format: 'csv' | 'json' | 'sql') {
  const rowsCount = exportRows.value.length
  if (!rowsCount) { toast.warning('没有可导出的数据'); return }
  const base = props.title || 'result'
  try {
    if (format === 'csv') {
      downloadBlob(toCsv(), `${base}.csv`, 'text/csv;charset=utf-8', true)
    } else if (format === 'json') {
      downloadBlob(toJson(), `${base}.json`, 'application/json;charset=utf-8')
    } else {
      downloadBlob(toSqlInsert(), `${base}.sql`, 'text/plain;charset=utf-8')
    }
    toast.success(`已导出 ${rowsCount} 行 ${format.toUpperCase()}`)
  } catch (e: unknown) {
    toast.error('导出失败: ' + (e instanceof Error ? e.message : String(e)))
  }
  exportMenuOpen.value = false
}

/** 点击下拉菜单外部时关闭（列显隐菜单 / 导出菜单），避免菜单常驻 */
function onDocMousedown(e: MouseEvent) {
  const el = e.target as HTMLElement | null
  // target 可能是 document 本身（无 closest），此时视为「点在菜单外」直接关闭
  const closest = (sel: string) => (el && typeof el.closest === 'function' ? !!el.closest(sel) : false)
  if (colMenuOpen.value && !closest('.ng-colmenu-wrap')) {colMenuOpen.value = false}
  if (exportMenuOpen.value && !closest('.ng-exportmenu-wrap')) {exportMenuOpen.value = false}
}

// ============ 键盘快捷键（Navicat 习惯） ============
/**
 * Ctrl/Cmd+S 保存 · Ctrl/Cmd+Z 撤销 · Ctrl/Cmd+N 新增行
 * Esc 取消编辑/关闭弹层 · 方向键移动选中单元格 · Ctrl/Cmd+C 复制单元格
 * 输入框内只放行「保存/撤销/取消」，避免抢走输入
 */
function onKeydown(e: KeyboardEvent) {
  const mod = e.metaKey || e.ctrlKey
  const target = e.target as HTMLElement | null
  const inInput = !!target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)

  // 查看器打开时只处理 Esc
  if (viewer.value.show) {
    if (e.key === 'Escape') { e.preventDefault(); closeViewer() }
    return
  }

  if (mod && e.key.toLowerCase() === 's') {
    e.preventDefault()
    if (hasUnsaved.value) { saveAll() }
    return
  }
  if (mod && e.key.toLowerCase() === 'f') {
    e.preventDefault()
    filterOpen.value = true
    return
  }
  if (mod && e.key.toLowerCase() === 'z') {
    if (inInput) {return}
    if (hasUnsaved.value) { e.preventDefault(); discardAll() }
    return
  }
  if (mod && e.key.toLowerCase() === 'n') {
    if (inInput || props.readonly) {return}
    e.preventDefault(); addNewRow(); return
  }
  if (e.key === 'Escape') {
    if (editingCell.value.row >= 0) { e.preventDefault(); cancelEdit() }
    else if (contextMenu.value.visible) { closeContextMenu() }
    else if (viewer.value.show) { closeViewer() }
    return
  }
  if (mod && e.key.toLowerCase() === 'c') {
    if (inInput) {return}
    if (selectedCell.value.row >= 0) { e.preventDefault(); copySelection() }
    return
  }
  // 方向键移动选中单元格（不在编辑态且不在输入框内）
  if (!inInput && editingCell.value.row < 0 && ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(e.key)) {
    const { row, col } = selectedCell.value
    const cols = visibleColumns.value
    const colIdx = cols.indexOf(col)
    let nextRow = row
    let nextCol = colIdx
    if (e.key === 'ArrowUp') { nextRow = Math.max(0, row - 1) }
    else if (e.key === 'ArrowDown') { nextRow = Math.min(visibleRows.value.length - 1, row + 1) }
    else if (e.key === 'ArrowLeft') { nextCol = Math.max(0, colIdx - 1) }
    else { nextCol = Math.min(cols.length - 1, colIdx + 1) }
    if (nextRow !== row || nextCol !== colIdx) {
      e.preventDefault()
      selectedCell.value = { row: nextRow < 0 ? 0 : nextRow, col: cols[nextCol < 0 ? 0 : nextCol] ?? cols[0] }
      // 把选中格滚动进视野
      nextTick(() => {
        document.querySelector('.ng-td-selected')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
      })
    }
  }
}

onMounted(() => {
  document.addEventListener('keydown', onKeydown)
  document.addEventListener('mousedown', onDocMousedown)
})
onBeforeUnmount(() => {
  document.removeEventListener('keydown', onKeydown)
  document.removeEventListener('mousedown', onDocMousedown)
})

// ============ 右键菜单 ============
interface ContextMenuItem { icon: string; label: string; action: () => void }
const contextMenu = ref<{ visible: boolean; x: number; y: number; items: ContextMenuItem[] }>({ visible: false, x: 0, y: 0, items: [] })
function closeContextMenu() { contextMenu.value.visible = false }

const ICON_COPY = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>'
const ICON_JSON = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/><line x1="16" y1="13" x2="8" y2="13"/><line x1="16" y1="17" x2="8" y2="17"/></svg>'
const ICON_DEL = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>'
const ICON_ADD = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>'
const ICON_REFRESH = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 2v6h-6"/><path d="M3 12a9 9 0 0 1 15-6.7L21 8"/><path d="M3 22v-6h6"/><path d="M21 12a9 9 0 0 1-15 6.7L3 16"/></svg>'
const ICON_FILTER = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3"/></svg>'
const ICON_VIEW = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/><circle cx="12" cy="12" r="3"/></svg>'

function onRowContext(event: MouseEvent, idx: number) {
  selectedCell.value.row = idx
  const row = props.rows[idx]
  const items: ContextMenuItem[] = [
    { icon: ICON_COPY, label: '复制单元格', action: () => { copySelection(); closeContextMenu() } },
    { icon: ICON_JSON, label: '复制整行 JSON', action: () => { copyRowJson(idx); closeContextMenu() } },
    { icon: ICON_FILTER, label: '筛选', action: () => { filterOpen.value = true; closeContextMenu() } },
  ]
  if (!props.readonly) {
    items.push({ icon: ICON_VIEW, label: '查看/编辑全文', action: () => { openViewer(idx, selectedCell.value.col || visibleColumns.value[0]); closeContextMenu() } })
    items.push({ icon: ICON_JSON, label: '复制整行为 JSON', action: () => { copyRowJson(idx); closeContextMenu() } })
    items.push({ icon: ICON_DEL, label: '删除此行', action: () => { confirmDeleteRow(row, idx); closeContextMenu() } })
  } else {
    items.push({ icon: ICON_VIEW, label: '查看全文', action: () => { openViewer(idx, selectedCell.value.col || visibleColumns.value[0]); closeContextMenu() } })
    items.push({ icon: ICON_JSON, label: '复制整行为 JSON', action: () => { copyRowJson(idx); closeContextMenu() } })
  }
  contextMenu.value = { visible: true, x: event.clientX, y: event.clientY, items }
}

function onTableContext(event: MouseEvent) {
  const items: ContextMenuItem[] = [
    { icon: ICON_REFRESH, label: '刷新', action: () => { emit('refresh'); closeContextMenu() } },
  ]
  if (!props.readonly) {
    items.unshift({ icon: ICON_ADD, label: '新增行', action: () => { addNewRow(); closeContextMenu() } })
  }
  contextMenu.value = { visible: true, x: event.clientX, y: event.clientY, items }
}

// ============ 工具 ============
function getRowHash(row: Record<string, unknown>): string {
  return JSON.stringify(row).slice(0, 50)
}
function formatValue(val: unknown): string {
  if (val === null || val === undefined) {return ''}
  if (typeof val === 'boolean') {return val ? 'true' : 'false'}
  if (val instanceof Boolean) {return val.valueOf() ? 'true' : 'false'}
  if (val instanceof Date) {
    if (isNaN(val.getTime())) {return String(val)}
    const pad = (n: number) => String(n).padStart(2, '0')
    return `${val.getFullYear()}-${pad(val.getMonth() + 1)}-${pad(val.getDate())} ${pad(val.getHours())}:${pad(val.getMinutes())}:${pad(val.getSeconds())}`
  }
  if (typeof val === 'bigint') {return val.toString()}
  if (val instanceof Uint8Array) {
    const hex = Array.from((val as Uint8Array).slice(0, 8)).map(b => b.toString(16).padStart(2, '0')).join('')
    return (val as Uint8Array).length > 8 ? `0x${hex}… (${(val as Uint8Array).length} bytes)` : `0x${hex}`
  }
  if (typeof val === 'number') {
    if (val > 1e11 && val < 1e15) {
      const d = new Date(val)
      if (!isNaN(d.getTime())) {
        const pad = (n: number) => String(n).padStart(2, '0')
        return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
      }
    }
    if (val > 1e8 && val < 1e11) {
      const d = new Date(val * 1000)
      if (!isNaN(d.getTime())) {
        const pad = (n: number) => String(n).padStart(2, '0')
        return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
      }
    }
    return String(val)
  }
  if (typeof val === 'string') {
    if (/^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}/.test(val)) {
      const d = new Date(val)
      if (!isNaN(d.getTime())) {
        const pad = (n: number) => String(n).padStart(2, '0')
        return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
      }
    }
    if (/^\d{4}-\d{2}-\d{2}$/.test(val)) {
      const d = new Date(val)
      if (!isNaN(d.getTime())) {return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`}
    }
    try {
      let parsed = JSON.parse(val)
      if (Array.isArray(parsed)) {
        parsed = parsed.map(item => (typeof item === 'string' ? (JSON.parse(item) ?? item) : item))
      }
      if (typeof parsed === 'boolean') {return parsed ? 'true' : 'false'}
      if (parsed === null) {return 'NULL'}
      if (typeof parsed === 'number') {return String(parsed)}
      if (typeof parsed === 'object') {
        const json = JSON.stringify(parsed)
        return json.length > 100 ? json.slice(0, 100) + '…' : json
      }
    } catch { /* not JSON */ }
  }
  return String(val)
}

// 供父组件回填查询耗时（SQL tab 用）
defineExpose({ recordExecTime: (ms: number) => { lastExecTime.value = ms } })

watch(() => props.rows.length, () => { selectedCell.value = { row: -1, col: '' } })
</script>

<style scoped>
/* Navicat 风格工具栏按钮 */
.ng-tb-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 6px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--color-base-content);
  opacity: 0.7;
  font-size: 11px;
  cursor: pointer;
  white-space: nowrap;
  transition: background 0.12s, opacity 0.12s;
}
.ng-tb-btn:hover:not(:disabled) { background: color-mix(in oklab, var(--color-primary) 12%, transparent); opacity: 1; }
.ng-tb-btn:disabled { opacity: 0.3; cursor: not-allowed; }
.ng-tb-btn-on { background: color-mix(in oklab, var(--color-primary) 15%, transparent); color: var(--color-primary); opacity: 1; }
.ng-tb-btn-text { padding: 0 8px; }
.ng-tb-btn-disabled { opacity: 0.25; }
.ng-tb-hint {
  display: inline-flex; align-items: center; height: 24px; padding: 0 6px;
  font-size: 10.5px; color: color-mix(in oklab, var(--color-base-content) 40%, transparent);
  white-space: nowrap;
}
.ng-tb-sep { width: 1px; height: 16px; background: var(--color-base-content); opacity: 0.12; margin: 0 3px; flex-shrink: 0; }
.ng-tb-badge-warn {
  display: inline-flex; align-items: center; gap: 3px;
  margin-left: 8px; padding: 1px 7px; border-radius: 999px;
  background: color-mix(in oklab, var(--color-warning) 15%, transparent);
  color: var(--color-warning); font-size: 10px; font-weight: 600;
}

/* 表头 */
.ng-th {
  background: var(--color-base-200);
  border: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
  border-top: 0;
  font-weight: 600;
  font-size: 11px;
  text-align: left;
  vertical-align: middle;
  white-space: nowrap;
  cursor: pointer;
  min-width: 60px;
  z-index: 5;
  position: relative;   /* 列宽拖拽手柄的定位基准 */
}
.ng-th:hover { background: color-mix(in oklab, var(--color-primary) 8%, var(--color-base-200)); }
.ng-th-sorted { color: var(--color-primary); }

/* ===== 列宽拖拽手柄 ===== */
.ng-col-resizer {
  position: absolute;
  top: 0;
  right: -3px;
  width: 6px;
  height: 100%;
  cursor: col-resize;
  z-index: 3;
  border-radius: 2px;
  transition: background 0.1s;
}
.ng-col-resizer:hover, .ng-col-resizing {
  background: color-mix(in oklab, var(--color-primary) 45%, transparent);
}

/* ===== 行勾选列 ===== */
.ng-th-check, .ng-td-check {
  width: 30px;
  min-width: 30px;
  max-width: 30px;
  padding: 0 !important;
  text-align: center;
  background: var(--color-base-100);
}
.ng-td-check { cursor: default; }
.ng-td-check:hover { background: var(--color-base-100) !important; }
.ng-tr-checked .ng-td {
  background: color-mix(in oklab, var(--color-primary) 9%, transparent);
}
.ng-tr-checked .ng-td-rownum, .ng-tr-checked .ng-td-check {
  background: color-mix(in oklab, var(--color-primary) 13%, transparent) !important;
}

/* ===== 批量操作提示胶囊 ===== */
.ng-tb-badge-info {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 8px;
  border-radius: 10px;
  font-size: 10.5px;
  font-weight: 600;
  background: color-mix(in oklab, var(--color-primary) 14%, transparent);
  color: var(--color-primary);
  white-space: nowrap;
}
.ng-tb-btn-danger { color: var(--color-error); }
.ng-tb-btn-danger:hover:not(:disabled) {
  background: color-mix(in oklab, var(--color-error) 12%, transparent);
}

/* ===== 编辑校验失败 ===== */
.ng-td-invalid { outline: 2px solid var(--color-error); outline-offset: -2px; }

/* ===== 导出下拉菜单项 ===== */
.ng-menu-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 5px 10px;
  border: 0;
  background: transparent;
  color: var(--color-base-content);
  font-size: 12px;
  text-align: left;
  cursor: pointer;
}
.ng-menu-item:hover { background: var(--color-base-200); }
.ng-menu-hint { margin-left: auto; font-size: 10px; color: color-mix(in oklab, var(--color-base-content) 40%, transparent); }

/* ===== 单元格查看器 ===== */
.ng-viewer { overflow: hidden; }
.ng-viewer-body { border: 0; }
.ng-viewer-body:focus { outline: none; }
.ng-btn-plain {
  height: 26px; padding: 0 12px; border-radius: 5px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 18%, transparent);
  background: var(--color-base-100); color: var(--color-base-content);
  font-size: 12px; cursor: pointer;
}
.ng-btn-plain:hover { background: var(--color-base-200); }
.ng-btn-primary-sm {
  height: 26px; padding: 0 14px; border-radius: 5px; border: 1px solid var(--color-primary);
  background: var(--color-primary); color: var(--color-primary-content);
  font-size: 12px; cursor: pointer;
}
.ng-btn-primary-sm:hover { background: color-mix(in oklab, var(--color-primary) 85%, black); }

/* 列头三行：字段名 / 类型 / 注释，各自独占一行。
   用 scoped 样式而非 Tailwind 任意值类，避免间距被压缩或类名未生成。 */
.ng-th-inner {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  padding: 5px 10px;
}
.ng-th-type {
  display: block;
  width: 100%;
  font-family: ui-monospace, 'SF Mono', Menlo, monospace;
  font-size: 9px;
  line-height: 1.25;
  color: color-mix(in oklab, var(--color-base-content) 45%, transparent);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ng-th-comment {
  display: block;
  width: 100%;
  font-size: 9px;
  line-height: 1.25;
  color: color-mix(in oklab, var(--color-base-content) 38%, transparent);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ng-th-rownum { width: 44px; min-width: 44px; text-align: center; font-family: ui-monospace, monospace; cursor: default; }
.ng-th-actions { width: 60px; min-width: 60px; text-align: center; cursor: default; }
.sticky-left { position: sticky; left: 0; z-index: 6; }

/* 单元格 */
.ng-td {
  border: 1px solid color-mix(in oklab, var(--color-base-content) 8%, transparent);
  padding: 3px 8px;
  font-size: 12px;
  line-height: 18px;
  white-space: nowrap;
  max-width: 420px;
  overflow: hidden;
  text-overflow: ellipsis;
  vertical-align: middle;
  cursor: cell;
}
.ng-td:hover { background: color-mix(in oklab, var(--color-primary) 7%, transparent); }
.ng-td-rownum {
  width: 44px; min-width: 44px; text-align: center;
  font-family: ui-monospace, monospace; font-size: 11px;
  color: color-mix(in oklab, var(--color-base-content) 55%, transparent);
  background: var(--color-base-100);
}
.ng-td-actions { width: 60px; min-width: 60px; text-align: center; background: var(--color-base-100); }
.ng-td-pk { color: var(--color-primary); font-weight: 600; background: color-mix(in oklab, var(--color-primary) 5%, transparent); }
.ng-td-selected { outline: 2px solid var(--color-primary); outline-offset: -2px; }
.ng-td-newrow { background: color-mix(in oklab, var(--color-success) 7%, transparent); }

.ng-tr:nth-child(even) .ng-td { background-color: rgba(0, 0, 0, 0.015); }
/* 占位行：只画数据区网格线，不参与交互与斑马纹。
   行号列要做成连续灰条：border-collapse 下相邻格边框会互相补位，
   仅改 border-color 不够，必须把该格边框整体去掉（border:0）。 */
.ng-tr-filler .ng-td { background-color: transparent !important; cursor: default; }
.ng-tr-filler .ng-td:hover { background-color: transparent !important; }
.ng-tr-filler .ng-td-rownum {
  background-color: var(--color-base-100) !important;
  border: 0 !important;
}
.ng-tr-new { background: color-mix(in oklab, var(--color-success) 7%, transparent); }
.ng-tr-modified .ng-td { background: color-mix(in oklab, var(--color-warning) 8%, transparent); }
.ng-tr-selected .ng-td { background: color-mix(in oklab, var(--color-primary) 10%, transparent); }

.ng-null { font-style: italic; font-size: 11px; font-family: ui-monospace, monospace; color: color-mix(in oklab, var(--color-base-content) 45%, transparent); }
.ng-val { font-family: ui-monospace, 'SF Mono', Menlo, monospace; font-size: 11.5px; }

.ng-cell-input {
  width: 100%; min-width: 120px;
  border: 1px solid var(--color-primary);
  border-radius: 3px;
  padding: 1px 5px;
  font-size: 11.5px;
  font-family: ui-monospace, 'SF Mono', Menlo, monospace;
  background: var(--color-base-100);
  color: var(--color-base-content);
  outline: none;
}
.ng-cell-textarea { min-height: 70px; resize: vertical; }

/* 状态栏 */
.ng-select {
  height: 20px; padding: 0 4px; font-size: 11px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 4px; background: var(--color-base-100); color: var(--color-base-content);
}
.ng-jump-input {
  width: 40px; height: 20px; text-align: center; font-size: 11px;
  font-family: ui-monospace, monospace;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 4px; background: var(--color-base-100); color: var(--color-base-content);
}
</style>
