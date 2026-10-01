import { describe, expect, it } from 'vitest'
import {
  simulateBase, simulatePlan, buildYearRows, calcPaidPeriods, addMonths,
  pmtEqualPI, pmtEqualPFirst, firstPayFromPeriods, fmtDate,
  type LoanOptions, type PlanRow,
} from '../tools/loanCalcLogic'

const baseOpts: LoanOptions = {
  amount: 1000000, rate: 4.2, totalMonths: 360, paidMonths: 0,
  method: 'equalPI', repayDay: 20, firstPayDate: { y: 2024, m: 1, d: 20 },
}

describe('还款公式', () => {
  it('等额本息月供', () => {
    // 100万 / 4.2% / 30年 → 约 4890.17 元/月
    expect(pmtEqualPI(1000000, 4.2, 360)).toBeCloseTo(4890.17, 1)
  })
  it('等额本金首月月供 = 本金/期数 + 本金*月利率', () => {
    // 1000000/360 + 1000000*0.0035 = 6277.78
    expect(pmtEqualPFirst(1000000, 4.2, 360)).toBeCloseTo(6277.78, 1)
  })
  it('零利率时等额本息退化为均摊本金', () => {
    expect(pmtEqualPI(120000, 0, 120)).toBeCloseTo(1000, 6)
  })
})

describe('基准模拟（不提前还款）', () => {
  it('等额本息 30 年总利息约 76.05 万，期末本金归零', () => {
    const b = simulateBase(baseOpts)
    const totalInt = b.interestArr.reduce((a, v) => a + v, 0)
    expect(b.payoffMonth).toBe(360)
    expect(totalInt).toBeGreaterThan(758000)
    expect(totalInt).toBeLessThan(763000)
    expect(b.balance[b.balance.length - 1]).toBeLessThan(0.01)
  })

  it('等额本金总利息 = P·r·(N+1)/2 约 63.18 万', () => {
    const b = simulateBase({ ...baseOpts, method: 'equalP' })
    const totalInt = b.interestArr.reduce((a, v) => a + v, 0)
    expect(b.payoffMonth).toBe(360)
    // 1000000*0.0035*361/2 = 631750
    expect(totalInt).toBeCloseTo(631750, -3)
  })
})

describe('提前还款计划', () => {
  it('缩短年限：期数减少且省息为正', () => {
    const base = simulateBase(baseOpts)
    const plan: PlanRow[] = [
      { year: 1, amount: 100000, strategy: 'shorten' },
      { year: 2, amount: 100000, strategy: 'shorten' },
    ]
    const p = simulatePlan(baseOpts, plan)
    expect(p.totalPrepay).toBeCloseTo(200000, 0)
    expect(p.relMonths).toBeLessThan(360)
    expect(p.monthly.filter(r => r.prepay > 0)).toHaveLength(2)
    expect(base.remainInterest - p.totalInterest).toBeGreaterThan(0)
  })

  it('减少月供：期数基本不变但月供下降', () => {
    const base = simulateBase(baseOpts)
    const p = simulatePlan(baseOpts, [{ year: 1, amount: 200000, strategy: 'reduce' }])
    const after = p.monthly.find(r => r.m > 12)
    expect(after).toBeDefined()
    expect(after!.monthly).toBeLessThan(base.baseMonthly)
    expect(Math.abs(p.relMonths - 360)).toBeLessThanOrEqual(2)
  })

  it('提前还款额不会超过剩余本金', () => {
    const p = simulatePlan(baseOpts, [{ year: 1, amount: 99999999, strategy: 'shorten' }])
    expect(p.totalPrepay).toBeLessThanOrEqual(1000000 + 1)
    expect(p.monthly[p.monthly.length - 1].balance).toBeLessThan(0.01)
  })
})

describe('已还期数推算', () => {
  it('首次还款日早于今天时得到正期数，且与月差吻合', () => {
    const fp = { y: 2024, m: 1, d: 20 }
    const n = calcPaidPeriods(fp, 20, false)
    const t = new Date()
    const expectN = (t.getFullYear() - 2024) * 12 + t.getMonth() + 1
    expect(n).toBeGreaterThan(0)
    expect(Math.abs(n - expectN)).toBeLessThanOrEqual(1)
  })

  it('当期标记未还时少算一期', () => {
    const fp = { y: 2024, m: 1, d: 20 }
    const paid = calcPaidPeriods(fp, 20, false)
    expect(calcPaidPeriods(fp, 20, true)).toBe(paid - 1)
  })

  it('首次还款日在未来时返回 0', () => {
    const future = addMonths({ y: 2099, m: 1, d: 1 }, 0, 20)
    expect(calcPaidPeriods(future, 20, false)).toBe(0)
  })
})

describe('日期推算', () => {
  it('跨年推进', () => {
    expect(fmtDate(addMonths({ y: 2024, m: 12, d: 20 }, 1, 20))).toBe('2025年1月20日')
    expect(fmtDate(addMonths({ y: 2024, m: 1, d: 20 }, 12, 20))).toBe('2025年1月20日')
  })
  it('负月数正确归一到上年（JS 取模为负的坑）', () => {
    expect(fmtDate(addMonths({ y: 2024, m: 1, d: 20 }, -1, 20))).toBe('2023年12月20日')
    expect(fmtDate(addMonths({ y: 2024, m: 1, d: 20 }, -13, 20))).toBe('2022年12月20日')
  })
  it('还款日超出当月天数时收敛到月末', () => {
    expect(addMonths({ y: 2024, m: 1, d: 31 }, 1, 31).d).toBe(29) // 2024 闰年 2 月
    expect(addMonths({ y: 2023, m: 1, d: 31 }, 1, 31).d).toBe(28)
  })
})

describe('逐年明细聚合', () => {
  it('按年聚合、含提前还款与累计省息', () => {
    const opts: LoanOptions = { ...baseOpts, paidMonths: 12 }
    const base = simulateBase(opts)
    const plan = simulatePlan(opts, [{ year: 1, amount: 100000, strategy: 'shorten' }])
    const rows = buildYearRows(opts, base, plan)
    expect(rows.length).toBeGreaterThan(0)
    expect(rows[0].prepay).toBe(100000)
    const last = rows[rows.length - 1]
    expect(last.savedCum).toBeGreaterThan(rows[0].savedCum)
  })

  it('12 期已还后的月供口径：等额本金用当前余额计息而非首期', () => {
    const opts: LoanOptions = { ...baseOpts, method: 'equalP', paidMonths: 12 }
    const plan = simulatePlan(opts, [])
    // 等额本金月供递减：当前月供需明显小于首月
    expect(plan.currentMonthly).toBeLessThan(plan.firstMonthly)
    expect(plan.currentMonthly).toBeGreaterThan(0)
  })
})

describe('默认值生成', () => {
  it('由已还期数反推首次还款日，与 calcPaidPeriods 自洽', () => {
    const fp = firstPayFromPeriods(12, 20)
    expect(calcPaidPeriods(fp, 20, false)).toBe(12)
  })

  // 回归：今天落在还款日之前时，旧的「往前 paid-1 个月」写法会少算一期
  // （2026-10-01 且还款日 20 号：10 月这期还没到，反推必须多退一个月）
  it('今天早于还款日时反推仍自洽（各还款日遍历）', () => {
    for (const day of [1, 5, 15, 20, 28, 31]) {
      for (const n of [1, 6, 12, 24, 60]) {
        const fp = firstPayFromPeriods(n, day)
        expect(calcPaidPeriods(fp, day, false)).toBe(n)
      }
    }
  })
})
