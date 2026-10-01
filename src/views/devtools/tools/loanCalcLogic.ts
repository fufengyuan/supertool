/**
 * 提前还房贷计算器 —— 核心计算逻辑
 *
 * 迁移自独立 HTML 页面（逐年自定义还款计划），抽出为纯函数便于单测与复用。
 * 计算口径与原页面完全一致：
 *  - 支持等额本息 / 等额本金
 *  - 首次还款日为主锚点，所有日期由它推算（与"今天"无关，保证结果稳定）
 *  - 已还期数由首次还款日自动推算
 *  - 提前还款在每年年末执行，可选「缩短年限」或「减少月供」
 */

export type RepayMethod = 'equalPI' | 'equalP'
export type PrepayStrategy = 'shorten' | 'reduce'

export interface LoanOptions {
  /** 贷款总额（元） */
  amount: number
  /** 年利率（%） */
  rate: number
  /** 贷款总期数（月） */
  totalMonths: number
  /** 已还期数（月） */
  paidMonths: number
  method: RepayMethod
  /** 每月还款日（1-31） */
  repayDay: number
  /** 首次还款日 */
  firstPayDate: DateParts | null
}

export interface DateParts { y: number; m: number; d: number }

export interface PlanRow {
  year: number
  amount: number
  strategy: PrepayStrategy
}

export interface MonthlyRow {
  m: number
  monthly: number
  interest: number
  principal: number
  prepay: number
  balance: number
  strategy: PrepayStrategy | null
}

export interface BaseResult {
  balance: number[]
  interestArr: number[]
  baseMonthly: number
  payoffMonth: number
  remainInterest: number
  remainPayment: number
}

export interface PlanResult {
  monthly: MonthlyRow[]
  balAtNow: number
  baseMonthly: number
  currentMonthly: number
  firstMonthly: number
  totalInterest: number
  totalPrepay: number
  payoffMonth: number
  relMonths: number
  finalMonthly: number
  startIdx: number
}

/* ============================================================
   金额 / 日期工具
   ============================================================ */

/** 保留两位小数的千分位金额 */
export function fmt(n: number): string {
  if (!isFinite(n)) {return '—'}
  const v = Math.abs(n) < 0.005 ? 0 : n
  return v.toLocaleString('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
}

/** 整数千分位金额 */
export function fmtInt(n: number): string {
  if (!isFinite(n)) {return '—'}
  const v = Math.abs(n) < 0.5 ? 0 : n
  return Math.round(v).toLocaleString('zh-CN')
}

/** 元 → 万（两位小数） */
export function wan(n: number): string {
  const v = Math.abs(n) < 0.5 ? 0 : n
  return (v / 10000).toLocaleString('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
}

/** 今天（本地时区），返回 {y, m, d} */
export function todayParts(): DateParts {
  const t = new Date()
  return { y: t.getFullYear(), m: t.getMonth() + 1, d: t.getDate() }
}

export function daysInMonth(y: number, m: number): number {
  return new Date(y, m, 0).getDate()
}

/**
 * 从基准日期起往后推 n 个月（n 可为负），并强制落在该月的 repayDay 号。
 * 注意：JS 的 % 对负数返回负值，必须归一化到 [0, 12)。
 */
export function addMonths(base: DateParts, n: number, repayDay: number): DateParts {
  const total = (base.m - 1) + n
  const y = base.y + Math.floor(total / 12)
  const m = (((total % 12) + 12) % 12) + 1
  const d = Math.min(repayDay, daysInMonth(y, m))
  return { y, m, d }
}

/** 格式化为 2039年8月20日 */
export function fmtDate(p: DateParts | null): string {
  if (!p) {return '—'}
  return `${p.y}年${p.m}月${p.d}日`
}

/** 格式化为 2039-08-20（用于 <input type=date> 回填） */
export function fmtDateISO(p: DateParts): string {
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${p.y}-${pad(p.m)}-${pad(p.d)}`
}

/** 星期几 */
export function weekdayOf(p: DateParts): string {
  const w = ['日', '一', '二', '三', '四', '五', '六']
  return '周' + w[new Date(p.y, p.m - 1, p.d).getDay()]
}

export function cmpDate(a: DateParts, b: DateParts): number {
  if (a.y !== b.y) {return a.y < b.y ? -1 : 1}
  if (a.m !== b.m) {return a.m < b.m ? -1 : 1}
  if (a.d !== b.d) {return a.d < b.d ? -1 : 1}
  return 0
}

/**
 * 由首次还款日推算已还期数（当期已还口径）。
 * 第 k 期还款日 = addMonths(firstPay, k-1, day)，返回满足「还款日 <= 今天」的最大 k。
 * @param unpayCurrent 为 true 时当前这一期视为未还（少算一期）
 */
export function calcPaidPeriods(firstPay: DateParts | null, repayDay: number, unpayCurrent: boolean): number {
  if (!firstPay) {return 0}
  const today = todayParts()
  if (cmpDate(today, addMonths(firstPay, 0, repayDay)) < 0) {return 0}
  let n = (today.y - firstPay.y) * 12 + (today.m - firstPay.m) + 1
  if (n < 1) {n = 1}
  while (n > 1 && cmpDate(addMonths(firstPay, n - 1, repayDay), today) > 0) {n--}
  while (cmpDate(addMonths(firstPay, n, repayDay), today) <= 0) {n++}
  if (unpayCurrent && n > 0) {n -= 1}
  return n
}

/**
 * 由「已还期数」反推首次还款日（用于生成默认值）。
 *
 * 必须与 calcPaidPeriods 严格自洽：后者按「还款日 <= 今天」判定已还期数，
 * 所以这里不能简单用「今天往前 (paid-1) 个月」——当今天落在了还款日之前时，
 * 那个日期对应的期数其实是 paid-1（第 paid 期尚未到），会造成默认值少一期。
 * 做法：先按 paid 反推，再用 calcPaidPeriods 校正（最多回退一位）。
 */
export function firstPayFromPeriods(paid: number, repayDay: number): DateParts {
  const t = todayParts()
  const target = Math.max(1, paid)
  let guess = addMonths(t, -(target - 1), repayDay)
  // 若第 target 期尚未到（今天早于还款日），需把首期再往前挪一个月
  if (calcPaidPeriods(guess, repayDay, false) < target) {
    guess = addMonths(guess, -1, repayDay)
  }
  return guess
}

/* ============================================================
   核心公式
   ============================================================ */

/** 等额本息：每月还款额 */
export function pmtEqualPI(P: number, annualRate: number, months: number): number {
  const r = annualRate / 12 / 100
  if (r === 0) {return P / months}
  const f = Math.pow(1 + r, months)
  return P * r * f / (f - 1)
}

/** 等额本金：首月还款额（每月递减） */
export function pmtEqualPFirst(P: number, annualRate: number, months: number): number {
  const r = annualRate / 12 / 100
  return P / months + P * r
}

/* ============================================================
   模拟
   ============================================================ */

/** 基准：完全不提前还（自今日起） */
export function simulateBase(o: LoanOptions): BaseResult {
  const r = o.rate / 12 / 100
  const N = o.totalMonths
  const isEqualP = o.method === 'equalP'
  const baseMonthly = isEqualP ? pmtEqualPFirst(o.amount, o.rate, N) : pmtEqualPI(o.amount, o.rate, N)
  const basePrincipal = isEqualP ? o.amount / N : null

  let bal = o.amount
  let m = 0
  let totalInterest = 0
  let totalPayment = 0
  let paidInterest = 0
  let paidPayment = 0
  const balance = [bal]
  const interestArr = [0]

  while (bal > 0.005 && m < N * 3) {
    m++
    const interest = bal * r
    let principal = isEqualP ? (basePrincipal as number) : (baseMonthly - interest)
    if (principal > bal) {principal = bal}
    bal -= principal
    totalInterest += interest
    totalPayment += principal + interest
    if (m <= o.paidMonths) {
      paidInterest += interest
      paidPayment += principal + interest
    }
    balance.push(Math.max(bal, 0))
    interestArr.push(interest)
  }

  return {
    balance, interestArr, baseMonthly, payoffMonth: m,
    remainInterest: totalInterest - paidInterest,
    remainPayment: totalPayment - paidPayment,
  }
}

/** 主模拟：逐年自定义计划 */
export function simulatePlan(o: LoanOptions, plan: PlanRow[]): PlanResult {
  const r = o.rate / 12 / 100
  const N = o.totalMonths
  const isEqualP = o.method === 'equalP'
  const baseMonthly = isEqualP ? pmtEqualPFirst(o.amount, o.rate, N) : pmtEqualPI(o.amount, o.rate, N)
  const basePrincipal = isEqualP ? o.amount / N : null

  // 1) 先推进到「当前」
  let bal = o.amount
  let m = 0
  let curMonthly = baseMonthly
  let curPrincipal: number | null = basePrincipal
  while (m < o.paidMonths && bal > 0.005) {
    m++
    const interest = bal * r
    let principal = isEqualP ? (basePrincipal as number) : (curMonthly - interest)
    if (principal > bal) {principal = bal}
    bal -= principal
  }
  const balAtNow = bal

  // 2) 当前（下一期）实际月供：
  //    等额本金每月还本固定、月供随余额递减 → 不能用首期月供代表当前（会高估）
  const currentMonthly = isEqualP ? ((basePrincipal as number) + balAtNow * r) : baseMonthly
  const firstMonthly = isEqualP ? ((basePrincipal as number) + o.amount * r) : baseMonthly

  const planMap = new Map<number, PlanRow>()
  plan.forEach(p => { if (p.amount > 0) {planMap.set(p.year, p)} })

  const maxIter = N * 4 + 2400
  const monthly: MonthlyRow[] = []
  let relMonth = 0
  let totalInterest = 0
  let totalPrepay = 0

  monthly.push({ m: 0, monthly: 0, interest: 0, principal: 0, prepay: 0, balance: balAtNow, strategy: null })

  while (bal > 0.005 && relMonth < maxIter) {
    relMonth++
    const interest = bal * r
    let principal: number
    let pay: number
    if (isEqualP) {
      principal = curPrincipal != null ? curPrincipal : (basePrincipal as number)
      if (principal > bal) {principal = bal}
      pay = principal + interest
    } else {
      pay = curMonthly
      principal = pay - interest
      if (principal > bal) { principal = bal; pay = principal + interest }
      if (principal <= 0) { principal = bal; pay = principal + interest }
    }
    bal -= principal
    totalInterest += interest

    let prepay = 0
    let strat: PrepayStrategy | null = null
    if (relMonth % 12 === 0) {
      const yr = relMonth / 12
      const cfg = planMap.get(yr)
      if (cfg && bal > 0.005) {
        prepay = Math.min(cfg.amount, bal)
        bal -= prepay
        totalPrepay += prepay
        strat = cfg.strategy
        if (strat === 'reduce' && bal > 0.005) {
          const remain = N - o.paidMonths - relMonth
          const safeRemain = remain > 0 ? remain : 1
          if (isEqualP) {curPrincipal = bal / safeRemain}
          else {curMonthly = pmtEqualPI(bal, o.rate, safeRemain)}
        }
      }
    }
    monthly.push({
      m: relMonth, monthly: pay, interest, principal, prepay,
      balance: Math.max(bal, 0), strategy: strat,
    })
  }

  return {
    monthly, balAtNow, baseMonthly, currentMonthly, firstMonthly,
    totalInterest, totalPrepay,
    payoffMonth: o.paidMonths + relMonth, relMonths: relMonth, finalMonthly: curMonthly,
    startIdx: o.paidMonths,
  }
}

/* ============================================================
   派生统计
   ============================================================ */

export interface YearRow {
  y: number
  monthly: number
  interest: number
  principal: number
  prepay: number
  balance: number
  strategy: PrepayStrategy | null
  monthsCount: number
  /** 相对基准的累计已省利息 */
  savedCum: number
}

/** 把逐月结果聚合成逐年明细（含相对基准的累计省息） */
export function buildYearRows(o: LoanOptions, base: BaseResult, plan: PlanResult): YearRow[] {
  const years: YearRow[] = []
  let curYear: YearRow | null = null

  plan.monthly.slice(1).forEach(row => {
    const y = Math.ceil(row.m / 12)
    if (!curYear || curYear.y !== y) {
      curYear = {
        y, monthly: 0, interest: 0, principal: 0, prepay: 0,
        balance: 0, strategy: null, monthsCount: 0, savedCum: 0,
      }
      years.push(curYear)
    }
    curYear.monthly = row.monthly || curYear.monthly
    curYear.interest += row.interest
    curYear.principal += row.principal
    curYear.prepay += row.prepay
    curYear.balance = row.balance
    curYear.monthsCount++
    if (row.strategy) {curYear.strategy = row.strategy}
  })

  // 基准侧逐月累计利息（自当前起），计划侧同步累计，差值即已省
  const baseInts = base.interestArr
  let baseCum = 0
  let planCum = 0
  for (const row of plan.monthly.slice(1)) {
    const baseIdx = o.paidMonths + row.m
    baseCum += baseIdx < baseInts.length ? baseInts[baseIdx] : 0
    planCum += row.interest
    const yr = years.find(v => v.y === Math.ceil(row.m / 12))
    if (yr) {yr.savedCum = baseCum - planCum}
  }
  return years
}
