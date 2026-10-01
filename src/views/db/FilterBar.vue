<template>
  <div class="ng-filter border-b border-base-content/10 bg-base-100 shrink-0">
    <!-- 条件行（Navicat：勾选框 + 字段 + 操作符 + 值 [+]） -->
    <div v-for="(cond, idx) in conditions" :key="cond.id" class="ng-filter-row">
      <input type="checkbox" class="checkbox checkbox-xs shrink-0" :checked="cond.enabled !== false" @change="cond.enabled = cond.enabled === false" />
      <span v-if="idx > 0" class="ng-logic">{{ cond.logic }}</span>
      <select v-else v-model="firstLogic" class="ng-logic-select">
        <option value="WHERE">WHERE</option>
        <option value="AND">AND</option>
        <option value="OR">OR</option>
      </select>
      <select v-model="cond.column" class="ng-filter-select ng-filter-col" title="字段">
        <option value="">选择字段</option>
        <option v-for="col in columns" :key="col" :value="col">{{ col }}</option>
      </select>
      <select v-model="cond.operator" class="ng-filter-select ng-filter-op" title="操作符" @change="onOperatorChange(cond)">
        <optgroup label="比较">
          <option value="=">=</option>
          <option value="!=">!=</option>
          <option value=">">&gt;</option>
          <option value="<">&lt;</option>
          <option value=">=">&gt;=</option>
          <option value="<=">&lt;=</option>
        </optgroup>
        <optgroup label="模糊匹配">
          <option value="LIKE">包含</option>
          <option value="NOT LIKE">不包含</option>
        </optgroup>
        <optgroup label="范围/集合">
          <option value="IN">在列表中</option>
          <option value="NOT IN">不在列表中</option>
          <option value="BETWEEN">介于</option>
        </optgroup>
        <optgroup label="空值">
          <option value="IS NULL">为空</option>
          <option value="IS NOT NULL">不为空</option>
        </optgroup>
      </select>
      <template v-if="needsValue(cond.operator)">
        <template v-if="cond.operator === 'BETWEEN'">
          <input v-model="cond.value" class="ng-filter-input" placeholder="最小值" @keydown.enter="apply" />
          <span class="text-[10px] text-base-content/50">至</span>
          <input v-model="cond.value2" class="ng-filter-input" placeholder="最大值" @keydown.enter="apply" />
        </template>
        <input v-else v-model="cond.value" class="ng-filter-input ng-filter-value" :placeholder="placeholderFor(cond.operator)" @keydown.enter="apply" />
      </template>
      <span v-else class="flex-1"></span>
      <button class="ng-icon-btn" title="添加条件" @click="addCondition">
        <SvgIcon name="plus" size="13" />
      </button>
      <button class="ng-icon-btn ng-icon-btn-del" title="删除条件" @click="removeCondition(idx)">
        <SvgIcon name="x" size="13" />
      </button>
    </div>

    <!-- 排序方式 -->
    <div class="ng-sort-row">
      <span class="ng-label">排序方式</span>
      <button class="ng-icon-btn" title="添加排序规则" @click="addSort"><SvgIcon name="plus" size="13" /></button>
      <span class="text-[10.5px] text-base-content/40">点击「+」以添加排序规则</span>
      <div class="flex-1"></div>
      <button class="ng-btn ng-btn-primary" :disabled="!validCount" @click="apply">应用筛选 &amp; 排序</button>
      <button v-if="activeCount > 0" class="ng-btn" @click="clearAll">清除规则</button>
    </div>

    <!-- 排序规则明细 -->
    <div v-for="(s, i) in sorts" :key="s.id" class="ng-sort-detail">
      <span class="w-4"></span>
      <select v-model="s.column" class="ng-filter-select ng-filter-col">
        <option value="">选择字段</option>
        <option v-for="col in columns" :key="col" :value="col">{{ col }}</option>
      </select>
      <select v-model="s.direction" class="ng-filter-select ng-filter-op">
        <option value="asc">升序</option>
        <option value="desc">降序</option>
      </select>
      <div class="flex-1"></div>
      <button class="ng-icon-btn ng-icon-btn-del" title="删除" @click="sorts.splice(i, 1)">
        <SvgIcon name="x" size="13" />
      </button>
    </div>
  </div>
</template>

<script setup lang="ts">
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { ref, computed } from 'vue'

export interface FilterCondition {
  id: string
  column: string
  operator: string
  value: string
  value2?: string
  logic: 'AND' | 'OR'
  enabled?: boolean
}

export interface SortRule {
  id: string
  column: string
  direction: 'asc' | 'desc'
}

const props = defineProps<{
  columns: string[]
  initialConditions?: FilterCondition[]
}>()

const emit = defineEmits<{
  apply: [conditions: FilterCondition[]]
  clear: []
  close: []
}>()

const firstLogic = ref<'WHERE' | 'AND' | 'OR'>('WHERE')
const sorts = ref<SortRule[]>([])

function generateId(prefix: string): string {
  return `${prefix}_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`
}

// 默认带一条空行（Navicat 首次打开筛选面板的行为）
const conditions = ref<FilterCondition[]>(
  props.initialConditions?.length
    ? props.initialConditions.map(c => ({ ...c, enabled: c.enabled !== false }))
    : [{ id: generateId('fc'), column: '', operator: '', value: '', value2: '', logic: 'AND', enabled: true }]
)

const activeCount = computed(() =>
  conditions.value.filter(c => c.enabled !== false && c.column && c.operator).length
)
const validCount = activeCount

function addCondition() {
  conditions.value.push({
    id: generateId('fc'), column: '', operator: '', value: '', value2: '', logic: 'AND', enabled: true,
  })
}

function removeCondition(idx: number) {
  conditions.value.splice(idx, 1)
}

function onOperatorChange(cond: FilterCondition) {
  if (!needsValue(cond.operator)) {cond.value = ''; cond.value2 = ''}
}

function addSort() {
  sorts.value.push({ id: generateId('sr'), column: '', direction: 'asc' })
}

function clearAll() {
  conditions.value = [{ id: generateId('fc'), column: '', operator: '', value: '', value2: '', logic: 'AND', enabled: true }]
  sorts.value = []
  emit('clear')
}

function apply() {
  const valid = conditions.value.filter(c => c.enabled !== false && c.column && c.operator)
  emit('apply', valid)
}

function needsValue(op: string): boolean {
  return !!op && !['IS NULL', 'IS NOT NULL'].includes(op)
}

function placeholderFor(op: string): string {
  switch (op) {
    case 'LIKE':
    case 'NOT LIKE':
      return '输入文本（自动加 %）'
    case 'IN':
    case 'NOT IN':
      return '值1, 值2, 值3'
    default:
      return '输入值'
  }
}

defineExpose({ conditions, activeCount, sorts })
</script>

<style scoped>
.ng-filter { padding: 4px 8px 6px; }

.ng-filter-row { display: flex; align-items: center; gap: 6px; padding: 3px 0; }
.ng-logic {
  width: 44px; font-size: 10px; font-weight: 700;
  color: var(--color-primary); text-align: center; flex-shrink: 0;
}
.ng-logic-select {
  width: 62px; height: 22px; padding: 0 4px; font-size: 10px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 4px; background: var(--color-base-100); color: var(--color-base-content);
  flex-shrink: 0;
}
.ng-filter-select {
  height: 22px; padding: 0 4px; font-size: 11px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 4px; background: var(--color-base-100); color: var(--color-base-content);
}
.ng-filter-col { width: 150px; flex-shrink: 0; }
.ng-filter-op { width: 110px; flex-shrink: 0; }
.ng-filter-input {
  width: 110px; height: 22px; padding: 0 6px; font-size: 11px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 4px; background: var(--color-base-100); color: var(--color-base-content);
  outline: none;
}
.ng-filter-input:focus { border-color: var(--color-primary); }
.ng-filter-value { width: 180px; }

.ng-icon-btn {
  display: inline-flex; align-items: center; justify-content: center;
  width: 20px; height: 20px; padding: 0;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  border-radius: 4px; background: var(--color-base-100); color: var(--color-base-content);
  cursor: pointer; flex-shrink: 0; opacity: 0.75;
}
.ng-icon-btn:hover { background: color-mix(in oklab, var(--color-primary) 12%, transparent); opacity: 1; }
.ng-icon-btn-del:hover { color: var(--color-error); border-color: var(--color-error); background: color-mix(in oklab, var(--color-error) 10%, transparent); }

.ng-sort-row {
  display: flex; align-items: center; gap: 6px;
  padding: 6px 0 2px; margin-top: 4px;
  border-top: 1px dashed color-mix(in oklab, var(--color-base-content) 10%, transparent);
}
.ng-sort-detail { display: flex; align-items: center; gap: 6px; padding: 2px 0; }
.ng-label { font-size: 11px; font-weight: 600; color: color-mix(in oklab, var(--color-base-content) 60%, transparent); }

.ng-btn {
  display: inline-flex; align-items: center; gap: 4px;
  height: 24px; padding: 0 10px; border-radius: 5px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 15%, transparent);
  background: var(--color-base-100); color: var(--color-base-content);
  font-size: 11px; cursor: pointer; white-space: nowrap;
}
.ng-btn:hover:not(:disabled) { background: var(--color-base-200); }
.ng-btn:disabled { opacity: 0.4; cursor: not-allowed; }
.ng-btn-primary {
  border-color: var(--color-primary); background: var(--color-primary); color: var(--color-primary-content);
}
</style>
