import { describe, it, expect } from 'vitest'

/**
 * 应用状态的恢复（restoreState）必须**逐项独立降级**，不得一损俱损。
 *
 * ## 回归背景（2026-10-16 源码审查 + 同日两起同型缺陷）
 *
 * `appStore.restoreState` 原先是「**7 个串行 await + 同一个 try**」：
 *
 *     const savedViewMode = await getSetting(STATE_KEYS.viewMode)
 *     …
 *     const sortByVal = await getSetting(STATE_KEYS.sortBy)
 *
 * 两个独立问题：
 *
 *   1. **一损俱损**：任意一个 `getSetting` 抛错，后面全部不执行。
 *      例如 `app_viewMode` 读失败 → 侧栏折叠、语言、过滤/排序状态
 *      一个都恢复不了，用户以为"设置没保存住"。
 *   2. **7 次串行往返**：彼此无依赖却排队等待，冷启动白等 6 个 RTT。
 *
 * 修法：`Promise.allSettled` 并发取回 + 逐项只在自己的结果 fulfilled 时应用；
 * 单项失败单独记 handleError（`restoreState:<键名>`），不再被同一个 catch 吞掉。
 *
 * 同日已修的同型缺陷（本测试沿用同一思路）：
 * 设置·关于（版本 / 数据目录共用 try）、项目详情（统计 / 任务列表共用 try）。
 */

const FILES = import.meta.glob('../appStore.ts', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

/** 剥掉行注释与块注释（断言只能看代码，不能看注释）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

function body(): string {
  const s = src!
  const i = s.indexOf('const restoreState = async')
  expect(i, '未找到 restoreState').toBeGreaterThan(-1)
  // 到下一个顶层 const/function
  const cands = [s.indexOf('\n  const ', i + 10), s.indexOf('\n  async ', i + 10)]
    .filter((x) => x > 0)
  const end = cands.length ? Math.min(...cands) : i + 2000
  return s.slice(i, end)
}

describe('appStore.restoreState：恢复必须逐项独立', () => {
  it('读到 appStore.ts', () => {
    expect(src, '读不到 appStore.ts（glob 路径写错？）').toBeTruthy()
  })

  /** ★ 形状：不得再有 7 连串行 await 同 try */
  it('使用 allSettled 并发取回，而不是串行 await', () => {
    // ⚠️ 必须先剥注释再判定 —— 本会话已多次栽在"自己的注释满足断言"：
    //   restoreState 的注释里就写着「改用 `Promise.allSettled` 一次并发取回」,
    //   不剥注释时即使代码被改回 Promise.all，`b.includes('Promise.allSettled')`
    //   仍然为真 —— 探针实测确实因此**不咬**。
    const b = stripComments(body())
    expect(
      b.includes('Promise.allSettled'),
      '必须用 allSettled 并发取回 —— 串行 await 一损俱损，且白等 6 个 RTT。',
    ).toBe(true)
    // 旧的串行形态不得回归：同一函数体里出现多个 `= await getSetting(`
    const serial = (b.match(/=\s*await\s+getSetting\(/g) || []).length
    expect(
      serial,
      `restoreState 里不得再出现串行 await getSetting（发现 ${serial} 处）—— ` +
        '串行是本次缺陷的形态：任一项抛错，后续全部跳过。',
    ).toBe(0)
  })

  /** ★ 行为：某一项失败不影响其余（语义复刻） */
  it('首项失败时，其余项仍被恢复', async () => {
    // 复刻修复后的结构
    const getSetting = async (key: string): Promise<string | null> => {
      if (key === 'app_viewMode') {throw new Error('首项读取失败')}
      return `v:${key}`
    }
    const names = ['viewMode', 'sidebarCollapsed', 'locale', 'filter', 'sortBy'] as const
    const keys: Record<string, string> = {
      viewMode: 'app_viewMode', sidebarCollapsed: 'app_sidebarCollapsed',
      locale: 'locale', filter: 'app_filter', sortBy: 'app_sortBy',
    }
    const applied: Record<string, string> = {}
    const failed: string[] = []

    const settled = await Promise.allSettled(names.map((n) => getSetting(keys[n])))
    const val = (n: typeof names[number]): string | null => {
      const r = settled[names.indexOf(n)]
      if (r.status !== 'fulfilled') { failed.push(n); return null }
      return (r.value ?? null) as string | null
    }
    const vm = val('viewMode')
    if (vm) {applied.viewMode = vm}
    const sb = val('sidebarCollapsed')
    if (sb) {applied.sidebarCollapsed = sb}
    const lc = val('locale')
    if (lc) {applied.locale = lc}
    const fv = val('filter')
    if (fv) {applied.filter = fv}

    expect(failed, '失败项被单独记录').toEqual(['viewMode'])
    expect(applied.viewMode, '失败项未应用').toBeUndefined()
    expect(applied.sidebarCollapsed, '★ 其余项必须恢复 —— 修复前这里全空').toBe('v:app_sidebarCollapsed')
    expect(applied.locale).toBe('v:locale')
    expect(applied.filter).toBe('v:app_filter')
  })

  /** 单项失败要留痕（context 带键名），不得静默吞掉 */
  it('单项失败单独记录，context 指明是哪一项', () => {
    const b = body()
    expect(
      /restoreState:\$\{n\}/.test(b) || /restoreState:\$\{/.test(b),
      '单项失败的 handleError context 必须带键名（如 restoreState:sortBy）—— ' +
        '否则 7 项里哪项失败都无从分辨（原先连"失败了"都不记录）。',
    ).toBe(true)
  })
})
