<template>
  <ToolPage
    icon="home"
    name="房贷提前还款计算"
    description="逐年自定义提前还款计划，测算结清日期与节省利息"
    @back="$emit('back')"
  >
    <!-- ═══ 贷款基本信息 ═══ -->
    <div class="bg-base-100 border border-base-content/10 rounded-xl p-4">
      <h4 class="text-xs font-semibold text-base-content/70 mb-3 flex items-center gap-1.5">
        <SvgIcon name="home" size="12" /> 贷款基本信息
      </h4>
      <div class="grid grid-cols-[repeat(auto-fit,minmax(158px,1fr))] gap-3">
        <label class="block">
          <span class="text-[11px] font-medium text-base-content/50 mb-1 block">贷款总额（元）</span>
          <input v-model.number="amount" type="number" class="input input-bordered input-sm w-full bg-base-200/60 font-mono" />
        </label>
        <label class="block">
          <span class="text-[11px] font-medium text-base-content/50 mb-1 block">年利率（%）</span>
          <input v-model.number="rate" type="number" step="0.01" class="input input-bordered input-sm w-full bg-base-200/60 font-mono" />
        </label>
        <label class="block">
          <span class="text-[11px] font-medium text-base-content/50 mb-1 block">贷款期限（年）</span>
          <input v-model.number="years" type="number" class="input input-bordered input-sm w-full bg-base-200/60 font-mono" />
        </label>
        <label class="block">
          <span class="text-[11px] font-medium text-base-content/50 mb-1 block">还款方式</span>
          <select v-model="method" class="select select-bordered select-sm w-full">
            <option value="equalPI">等额本息</option>
            <option value="equalP">等额本金</option>
          </select>
        </label>
        <label class="block">
          <span class="text-[11px] font-medium text-base-content/50 mb-1 block">首次还款日</span>
          <input v-model="firstPayDate" type="date" class="input input-bordered input-sm w-full bg-base-200/60" />
        </label>
        <label class="block">
          <span class="text-[11px] font-medium text-base-content/50 mb-1 block">每月还款日</span>
          <input v-model.number="repayDay" type="number" min="1" max="31" class="input input-bordered input-sm w-full bg-base-200/60 font-mono" />
        </label>
        <label class="block">
          <span class="text-[11px] font-medium text-base-content/50 mb-1 block">当期月供状态</span>
          <select v-model="currentPaid" class="select select-bordered select-sm w-full">
            <option value="paid">本月已还</option>
            <option value="unpaid">本月未还</option>
          </select>
        </label>
      </div>
      <p class="text-[11px] text-base-content/45 mt-3 leading-relaxed">
        已还期数由「首次还款日」自动推算（当前已还
        <b class="text-base-content/70">{{ paidMonths }}</b> 期），无需手填。
      </p>
    </div>

    <!-- ═══ 逐年提前还款计划 ═══ -->
    <div class="bg-base-100 border border-base-content/10 rounded-xl p-4">
      <div class="flex items-center justify-between gap-3 mb-3 flex-wrap">
        <h4 class="text-xs font-semibold text-base-content/70 flex items-center gap-1.5">
          <SvgIcon name="calendar" size="12" /> 逐年提前还款计划
          <span class="badge badge-ghost badge-xs">{{ planRows.length }} 年</span>
        </h4>
        <div class="flex flex-wrap gap-1.5">
          <button class="btn btn-ghost btn-xs" @click="fillAll(50000)">填 5 万</button>
          <button class="btn btn-ghost btn-xs" @click="fillAll(100000)">填 10 万</button>
          <button class="btn btn-ghost btn-xs" @click="fillAll(200000)">填 20 万</button>
          <button class="btn btn-ghost btn-xs" @click="setAllStrategy('shorten')">全部缩短年限</button>
          <button class="btn btn-ghost btn-xs" @click="setAllStrategy('reduce')">全部减少月供</button>
          <button class="btn btn-ghost btn-xs" @click="addRows(1)">+1 年</button>
          <button class="btn btn-ghost btn-xs" @click="addRows(5)">+5 年</button>
          <button class="btn btn-ghost btn-xs text-base-content/50 hover:text-error" @click="clearPlan">清空</button>
        </div>
      </div>

      <div v-if="planRows.length === 0" class="text-[11px] text-base-content/40 text-center py-6">
        暂无计划。点击「+1 年」添加每年年末的提前还款安排。
      </div>
      <div v-else class="max-h-64 overflow-y-auto rounded-lg border border-base-content/10">
        <table class="table table-xs w-full">
          <thead class="sticky top-0 bg-base-200 z-10">
            <tr>
              <th class="w-20">第几年</th>
              <th>提前还款金额（元）</th>
              <th class="w-48">当年处理方式</th>
              <th class="w-10"></th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="(row, idx) in planRows" :key="idx">
              <td><span class="badge badge-ghost badge-sm">第 {{ row.year }} 年</span></td>
              <td>
                <input
                  v-model.number="row.amount" type="number" step="10000"
                  class="input input-bordered input-xs w-full bg-base-200/60 font-mono"
                />
              </td>
              <td>
                <select v-model="row.strategy" class="select select-bordered select-xs w-full">
                  <option value="shorten">缩短年限（月供不变）</option>
                  <option value="reduce">减少月供（年限不变）</option>
                </select>
              </td>
              <td>
                <button class="btn btn-ghost btn-xs text-base-content/40 hover:text-error" @click="removeRow(idx)">
                  <SvgIcon name="x" size="11" />
                </button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <div class="flex gap-2 mt-3">
        <button class="btn btn-primary btn-sm" @click="calc"><SvgIcon name="play" size="12" /> 开始计算</button>
        <button class="btn btn-ghost btn-sm" @click="reset">重置</button>
      </div>
    </div>

    <!-- ═══ 结果 ═══ -->
    <template v-if="result">
      <!-- 结清时间 -->
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-4">
        <h4 class="text-xs font-semibold text-base-content/70 mb-3 flex items-center gap-1.5">
          <SvgIcon name="checkCircle" size="12" /> 结清时间
        </h4>
        <div v-if="result.savedMonths <= 0" class="text-xs text-base-content/60 leading-relaxed">
          当前计划未缩短结清时间。尝试提高每年提前还款金额，或改用「缩短年限」方式。
        </div>
        <div v-else class="flex flex-wrap gap-6 items-baseline">
          <div>
            <div class="text-[11px] text-base-content/45 mb-1">预计结清日期</div>
            <div class="text-2xl font-bold text-success tabular-nums">{{ fmtDate(result.datePlan) }}</div>
            <div class="text-[11px] text-base-content/45 mt-0.5">
              {{ weekdayOf(result.datePlan) }} · 还需再还 <b>{{ result.plan.relMonths }}</b> 个月
              （约 {{ (result.plan.relMonths / 12).toFixed(1) }} 年）
            </div>
          </div>
          <div class="border-l border-base-content/10 pl-6">
            <div class="text-[11px] text-base-content/45 mb-1">比原计划提前</div>
            <div class="text-2xl font-bold text-primary">{{ (result.savedMonths / 12).toFixed(1) }} 年</div>
            <div class="text-[11px] text-base-content/45 mt-0.5">
              原计划 {{ fmtDate(result.dateOriginal) }} 结清 → 提前
              {{ Math.floor(result.savedMonths / 12) }} 年 {{ result.savedMonths % 12 }} 个月
            </div>
          </div>
          <div class="border-l border-base-content/10 pl-6">
            <div class="text-[11px] text-base-content/45 mb-1">累计节省利息</div>
            <div class="text-2xl font-bold text-success">¥{{ fmtInt(result.saved) }}</div>
            <div class="text-[11px] text-base-content/45 mt-0.5">约 {{ wan(result.saved) }} 万</div>
          </div>
        </div>
      </div>

      <!-- 关键指标 -->
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-4">
        <h4 class="text-xs font-semibold text-base-content/70 mb-3 flex items-center gap-1.5">
          <SvgIcon name="trendingUp" size="12" /> 关键指标
        </h4>
        <div class="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] gap-3">
          <div v-for="k in kpis" :key="k.label" class="p-3 bg-base-200/50 rounded-lg">
            <div class="text-[11px] text-base-content/45 mb-1">{{ k.label }}</div>
            <div class="text-sm font-bold font-mono" :class="k.tone">{{ k.value }}</div>
            <div v-if="k.sub" class="text-[10px] text-base-content/40 mt-0.5 leading-tight">{{ k.sub }}</div>
          </div>
        </div>
      </div>

      <!-- 剩余本金走势 -->
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-4">
        <h4 class="text-xs font-semibold text-base-content/70 mb-3 flex items-center gap-1.5">
          <SvgIcon name="trendingDown" size="12" /> 剩余本金走势（按月）
        </h4>
        <div class="flex gap-4 mb-2 text-[11px] text-base-content/55">
          <span class="flex items-center gap-1.5">
            <span class="inline-block w-4 h-0.5 rounded" style="background: currentColor; opacity:.45"></span>不提前还
          </span>
          <span class="flex items-center gap-1.5">
            <span class="inline-block w-4 h-0.5 rounded bg-primary"></span>当前计划
          </span>
          <span class="flex items-center gap-1.5">
            <span class="inline-block w-2 h-2 rounded-full bg-error"></span>提前还款节点
          </span>
        </div>
        <div ref="chartWrap" class="w-full" style="height: 240px">
          <canvas ref="chartCanvas" class="w-full h-full"></canvas>
        </div>
      </div>

      <!-- 逐年明细 -->
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-4">
        <h4 class="text-xs font-semibold text-base-content/70 mb-3 flex items-center gap-1.5">
          <SvgIcon name="list" size="12" /> 逐年明细
        </h4>
        <div class="max-h-96 overflow-auto rounded-lg border border-base-content/10">
          <table class="table table-xs w-full">
            <thead class="sticky top-0 bg-base-200 z-10">
              <tr>
                <th>年份区间</th>
                <th class="text-right">当年月供</th>
                <th class="text-right">当年还本</th>
                <th class="text-right">当年利息</th>
                <th class="text-right">其中提前还</th>
                <th>处理方式</th>
                <th class="text-right">年末剩余本金</th>
                <th class="text-right">累计已省利息</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="row in result.yearRows" :key="row.y">
                <td class="whitespace-nowrap">第 {{ row.y }} 年</td>
                <td class="text-right font-mono">{{ fmtInt(row.monthly) }}</td>
                <td class="text-right font-mono">{{ fmtInt(row.principal) }}</td>
                <td class="text-right font-mono text-base-content/60">{{ fmtInt(row.interest) }}</td>
                <td class="text-right font-mono" :class="row.prepay > 0 ? 'text-warning font-semibold' : 'text-base-content/30'">
                  {{ row.prepay > 0 ? fmtInt(row.prepay) : '—' }}
                </td>
                <td>
                  <span v-if="row.strategy" class="badge badge-outline badge-xs whitespace-nowrap">
                    {{ row.strategy === 'shorten' ? '缩短年限' : '减少月供' }}
                  </span>
                  <span v-else class="text-base-content/30">—</span>
                </td>
                <td class="text-right font-mono">{{ fmtInt(row.balance) }}</td>
                <td class="text-right font-mono" :class="row.savedCum > 0 ? 'text-success' : 'text-base-content/30'">
                  {{ row.savedCum > 0 ? fmtInt(row.savedCum) : '—' }}
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>
    </template>
  </ToolPage>
</template>

<script setup lang="ts">
defineOptions({ name: 'LoanCalcTool' })
import { ref, computed, onMounted, onUnmounted, nextTick, watch } from 'vue'
import ToolPage from '../components/ToolPage.vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import {
  type LoanOptions, type PlanRow, type BaseResult, type PlanResult, type YearRow,
  type RepayMethod, type PrepayStrategy, type DateParts,
  fmt, fmtInt, wan, fmtDate, fmtDateISO, weekdayOf,
  addMonths, calcPaidPeriods, firstPayFromPeriods, simulateBase, simulatePlan, buildYearRows,
} from './loanCalcLogic'

defineEmits<{ back: [] }>()

/* ---------- 输入 ---------- */
const amount = ref(1000000)
const rate = ref(4.2)
const years = ref(30)
const method = ref<RepayMethod>('equalPI')
const repayDay = ref(20)
const currentPaid = ref<'paid' | 'unpaid'>('paid')
const firstPayDate = ref('')

/* ---------- 计划 ---------- */
const planRows = ref<PlanRow[]>([{ year: 1, amount: 50000, strategy: 'shorten' }])

/* ---------- 结果 ---------- */
interface CalcResult {
  base: BaseResult
  plan: PlanResult
  yearRows: YearRow[]
  saved: number
  savedMonths: number
  datePlan: DateParts
  dateOriginal: DateParts
}
const result = ref<CalcResult | null>(null)

const paidMonths = computed(() => {
  const fp = parseIsoDate(firstPayDate.value)
  return calcPaidPeriods(fp, clampedRepayDay.value, currentPaid.value === 'unpaid')
})
const clampedRepayDay = computed(() => Math.min(31, Math.max(1, Math.round(repayDay.value || 20))))

function parseIsoDate(s: string): DateParts | null {
  if (!s) {return null}
  const [y, m, d] = s.split('-').map(Number)
  return y && m && d ? { y, m, d } : null
}

/** 由输入组装计算参数（首次还款日为主锚点，所有日期从它推算） */
function buildOptions(): LoanOptions | null {
  const fp = parseIsoDate(firstPayDate.value)
  return {
    amount: amount.value || 0,
    rate: rate.value || 0,
    totalMonths: Math.round((years.value || 0) * 12),
    paidMonths: calcPaidPeriods(fp, clampedRepayDay.value, currentPaid.value === 'unpaid'),
    method: method.value,
    repayDay: clampedRepayDay.value,
    firstPayDate: fp,
  }
}

/* ---------- KPI 卡片 ---------- */
const kpis = computed(() => {
  if (!result.value) {return []}
  const { base, plan } = result.value
  const isEqualP = method.value === 'equalP'
  const o = buildOptions()
  const dropPerMonth = isEqualP && o ? (o.amount / o.totalMonths) * (o.rate / 12 / 100) : 0
  const planTotalPay = plan.monthly.slice(1).reduce((s, r) => s + r.monthly + r.prepay, 0)
  return [
    {
      label: '当前月供',
      value: '¥' + fmtInt(plan.currentMonthly),
      tone: 'text-base-content',
      sub: isEqualP ? `等额本金 · 每月递减 ${fmt(dropPerMonth)} 元` : '等额本息 · 每月固定',
    },
    {
      label: '剩余本金',
      value: '¥' + fmtInt(plan.balAtNow),
      tone: 'text-base-content',
      sub: `占贷款额 ${((plan.balAtNow / (o?.amount || 1)) * 100).toFixed(1)}%`,
    },
    {
      label: '剩余总利息（本计划）',
      value: '¥' + fmtInt(plan.totalInterest),
      tone: 'text-base-content',
      sub: `不提前还需 ¥${fmtInt(base.remainInterest)}`,
    },
    {
      label: '计划提前还款合计',
      value: '¥' + fmtInt(plan.totalPrepay),
      tone: 'text-warning',
      sub: plan.monthly.filter(r => r.prepay > 0).length + ' 次提前还款',
    },
    {
      label: '剩余还款总额',
      value: '¥' + fmtInt(planTotalPay),
      tone: 'text-base-content',
      sub: '含本金 + 利息 + 提前还款',
    },
    {
      label: '共需再还',
      value: plan.relMonths + ' 个月',
      tone: 'text-info',
      sub: `约 ${(plan.relMonths / 12).toFixed(1)} 年`,
    },
  ]
})

/* ---------- 计划编辑 ---------- */
function renumber(): void {
  planRows.value.sort((a, b) => a.year - b.year)
  planRows.value.forEach((r, i) => { r.year = i + 1 })
}
function addRows(n: number): void {
  const start = planRows.value.length ? Math.max(...planRows.value.map(r => r.year)) + 1 : 1
  for (let i = 0; i < n; i++) {
    planRows.value.push({ year: start + i, amount: 50000, strategy: 'shorten' })
  }
}
function removeRow(idx: number): void {
  planRows.value.splice(idx, 1)
  renumber()
}
function fillAll(v: number): void {
  planRows.value.forEach(r => { r.amount = v })
}
function setAllStrategy(s: PrepayStrategy): void {
  planRows.value.forEach(r => { r.strategy = s })
}
function clearPlan(): void {
  planRows.value = []
}

/* ---------- 计算 ---------- */
function calc(): void {
  const o = buildOptions()
  if (!o || o.amount <= 0 || o.totalMonths <= 0) {return}
  renumber()
  const base = simulateBase(o)
  const plan = simulatePlan(o, planRows.value)
  const yearRows = buildYearRows(o, base, plan)

  const saved = base.remainInterest - plan.totalInterest
  const savedMonths = Math.max(0, (o.totalMonths - o.paidMonths) - plan.relMonths)
  const anchor = o.firstPayDate || firstPayFromPeriods(o.paidMonths || 1, o.repayDay)

  result.value = {
    base, plan, yearRows, saved, savedMonths,
    datePlan: addMonths(anchor, o.paidMonths + plan.relMonths - 1, o.repayDay),
    dateOriginal: addMonths(anchor, o.totalMonths - 1, o.repayDay),
  }
  // 图表需在容器可见后绘制（隐藏容器尺寸为 0）
  nextTick(() => requestAnimationFrame(drawChart))
}

function reset(): void {
  amount.value = 1000000
  rate.value = 4.2
  years.value = 30
  method.value = 'equalPI'
  repayDay.value = 20
  currentPaid.value = 'paid'
  firstPayDate.value = fmtDateISO(firstPayFromPeriods(12, 20))
  planRows.value = [{ year: 1, amount: 50000, strategy: 'shorten' }]
  result.value = null
}

/* ---------- Canvas 图表 ---------- */
const chartWrap = ref<HTMLElement | null>(null)
const chartCanvas = ref<HTMLCanvasElement | null>(null)

function drawChart(): void {
  const cvs = chartCanvas.value
  const wrap = chartWrap.value
  if (!cvs || !wrap || !result.value) {return}
  const rect = wrap.getBoundingClientRect()
  const W = rect.width
  const H = rect.height
  if (W < 10 || H < 10) {return}

  const dpr = window.devicePixelRatio || 1
  cvs.width = W * dpr
  cvs.height = H * dpr
  const ctx = cvs.getContext('2d')
  if (!ctx) {return}
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
  ctx.clearRect(0, 0, W, H)

  const cs = getComputedStyle(document.documentElement)
  const cText = cs.getPropertyValue('--color-base-content').trim() || '#666'
  const cPrimary = cs.getPropertyValue('--color-primary').trim() || '#2563eb'
  const cError = cs.getPropertyValue('--color-error').trim() || '#e03131'
  const cLine = cs.getPropertyValue('--color-base-300').trim() || '#e5e7eb'

  const startIdx = Math.max(0, Math.min(result.value.base.balance.length - 1, result.value.plan.startIdx || 0))
  const baseLine = result.value.base.balance.slice(startIdx)
  const planLine = result.value.plan.monthly.map(r => r.balance)
  const prepays = result.value.plan.monthly.filter(r => r.prepay > 0)

  const pad = { l: 62, r: 14, t: 12, b: 28 }
  const cw = W - pad.l - pad.r
  const ch = H - pad.t - pad.b
  const maxY = Math.max(...baseLine) * 1.05 || 1
  const maxX = Math.max(baseLine.length - 1, 1)
  const X = (i: number) => pad.l + (i / maxX) * cw
  const Y = (v: number) => pad.t + ch - (Math.max(v, 0) / maxY) * ch

  ctx.font = '10px -apple-system,sans-serif'
  ctx.strokeStyle = cLine
  ctx.fillStyle = cText
  ctx.globalAlpha = 0.65
  ctx.textAlign = 'right'
  ctx.textBaseline = 'middle'
  for (let k = 0; k <= 5; k++) {
    const v = maxY * k / 5
    const y = Y(v)
    ctx.beginPath()
    ctx.moveTo(pad.l, y)
    ctx.lineTo(W - pad.r, y)
    ctx.stroke()
    ctx.fillText((v / 10000).toLocaleString('zh-CN', { maximumFractionDigits: 0 }) + '万', pad.l - 6, y)
  }
  ctx.textAlign = 'center'
  ctx.textBaseline = 'top'
  const xSteps = Math.min(8, Math.floor(maxX / 12))
  for (let k = 0; k <= xSteps; k++) {
    const mi = Math.round(maxX * k / xSteps)
    ctx.fillText((mi / 12).toFixed(0) + '年', X(mi), H - pad.b + 6)
  }

  const line = (arr: number[], color: string, w: number) => {
    ctx.beginPath()
    ctx.strokeStyle = color
    ctx.lineWidth = w
    ctx.lineJoin = 'round'
    ctx.lineCap = 'round'
    arr.forEach((v, i) => { i === 0 ? ctx.moveTo(X(i), Y(v)) : ctx.lineTo(X(i), Y(v)) })
    ctx.stroke()
  }

  ctx.globalAlpha = 0.4
  line(baseLine, cText, 1.6)
  ctx.globalAlpha = 1
  line(planLine, cPrimary, 2.4)

  ctx.fillStyle = cError
  prepays.forEach(r => {
    const x = X(Math.min(r.m, maxX))
    ctx.beginPath()
    ctx.arc(x, Y(r.balance), 3, 0, Math.PI * 2)
    ctx.fill()
  })
  ctx.globalAlpha = 1
}

/* ---------- 生命周期 ---------- */
let ro: ResizeObserver | null = null

onMounted(() => {
  // 默认：首次还款日 = 今天往前 11 个月（即已还约 12 期）
  firstPayDate.value = fmtDateISO(firstPayFromPeriods(12, 20))
  if (chartWrap.value) {
    ro = new ResizeObserver(() => drawChart())
    ro.observe(chartWrap.value)
  }
  calc()
})

onUnmounted(() => {
  ro?.disconnect()
})

// 结果存在时容器才渲染，切换后重新挂载 ResizeObserver
watch(result, async (v) => {
  if (v) {
    await nextTick()
    if (chartWrap.value) {
      ro?.disconnect()
      ro = new ResizeObserver(() => drawChart())
      ro.observe(chartWrap.value)
      drawChart()
    }
  }
})
</script>
