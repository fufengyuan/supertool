import { describe, it, expect } from 'vitest'

/**
 * 「有效分类」必须只有**一个来源** —— 漏掉内置回退会产生恒 0 的无效查询。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 后端没有分类时，记账页会回退到**内置企业分类**（如「服务器费用」，属支出）。
 * 这个回退原先被**手写了 4 遍**：
 *
 *     formCategories / filteredCategories / incomeCategories / expenseCategories
 *
 * 而**第 5 处漏了** —— `loadRecords` 里的类型↔分类一致性检查：
 *
 *     const cat = categories.value.find(c => c.name === categoryFilter.value)
 *     if (cat && cat.type !== typeFilter.value) { categoryFilter.value = 'all' }
 *
 * 它查的是**空的** `categories.value`，于是 `cat` 恒 `undefined` → 不复位。
 * 完整链条：
 *
 *   1. 后端返回 0 个分类 → 表单用的是内置分类
 *   2. 用户用它记了一笔，再把类型切到「收入」
 *   3. 一致性检查查不到那个分类 → **不复位 categoryFilter**
 *   4. 查询带上 `type=income AND category=服务器费用`
 *
 * 实测该查询恒返回 `{records: [], total: 0}`，**没有任何提示** ——
 * 用户看到"记账本一条都没有"，其实是筛出了不可能存在的组合。
 *
 * ## 修法
 *
 * 抽 `effectiveCategories` 作为唯一来源（CLAUDE.md 第 19 条），
 * 5 处全部改用它。本测试同时锁：
 *   ① 一致性检查必须用共享源（不是裸 `categories.value`）；
 *   ② 不允许再出现手写的回退三元（防新增用法继续漏）。
 */

const FILES = import.meta.glob('../../../composables/useAccountingBook.ts', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

describe('记账：分类的内置回退必须只有一处', () => {
  it('读到 useAccountingBook.ts', () => {
    expect(src, '读不到 useAccountingBook.ts（glob 路径写错？）').toBeTruthy()
  })

  /** ★ 核心：一致性检查不得再查裸 categories.value */
  it('类型↔分类一致性检查使用共享的 effectiveCategories', () => {
    const s = src!
    const i = s.indexOf('const cat = ')
    expect(i, '未找到一致性检查（const cat = …）').toBeGreaterThan(-1)
    const line = s.slice(i, s.indexOf('\n', i))
    expect(
      line.includes('effectiveCategories.value.find'),
      '一致性检查必须用含内置回退的共享源 —— 原先查 `categories.value`，' +
        '后端无分类时 cat 恒 undefined，导致 type 与 category 冲突不被纠正，' +
        '产生恒 0 结果的无效查询（实测）。',
    ).toBe(true)
    expect(
      /categories\.value\.find\(/.test(line),
      '不得再直接查 categories.value：' + line,
    ).toBe(false)
  })

  /** ★ 反向：手写的回退三元不该再存在（防新增用法继续漏） */
  it('不允许出现手写的分类回退表达式', () => {
    const s = src!
    const code = s
      .split('\n')
      .filter((l) => !l.trim().startsWith('//') && !l.trim().startsWith('*'))
      .join('\n')
    // ⚠️ 必须**排除共享源自己的定义**：
    //   `const effectiveCategories = computed(() => categories.value.length ? … )`
    //   本身就含这个三元 —— 我第一版没排除它，断言恒失败。
    // ⚠️ 必须整块排除共享源的定义：
    //   `const effectiveCategories = computed(() => categories.value.length ? … )`
    //   的三元写在**续行**上 —— 我第一版只按行首过滤 `const effectiveCategories`，
    //   漏掉了续行，断言恒失败。这里用范围切除：从定义行到 `)\n`）。
    const defStart = code.indexOf('const effectiveCategories')
    const defEnd = code.indexOf(')\n', defStart)
    const withoutDef =
      defStart >= 0 && defEnd > defStart
        ? code.slice(0, defStart) + code.slice(defEnd + 2)
        : code
    const hits = (withoutDef.match(
      /categories\.value\.length\s*\?\s*categories\.value\s*:\s*getEnterpriseCategories\(\)/g,
    ) || []).length
    expect(
      hits,
      '共享源之外不得再出现手写的分类回退 —— 每一处独立回退都是' +
        '下一处漏写的温床（本缺陷就是这么来的：4 处有、第 5 处没有）。',
    ).toBe(0)
  })

  /** 共享源本身必须保留回退语义 */
  it('effectiveCategories 保留「空则回退」语义', () => {
    const s = src!
    const i = s.indexOf('const effectiveCategories = computed')
    expect(i, '未找到 effectiveCategories').toBeGreaterThan(-1)
    const body = s.slice(i, i + 260)
    expect(body.includes('categories.value.length'), '必须在为空时回退').toBe(true)
    expect(body.includes('getEnterpriseCategories()'), '回退目标必须是内置分类').toBe(true)
  })

  /** 语义复刻：证明修复能纠正那个无效组合 */
  it('内置分类存在时，冲突的类型筛选会被复位（修复前不会）', () => {
    const builtins = [
      { name: '服务器费用', type: 'expense' },
      { name: '客户回款', type: 'income' },
    ]
    const resolve = (dbCategories: typeof builtins, categoryFilter: string, typeFilter: string) => {
      // 修复后：用「有效分类」（含回退）
      const effective = dbCategories.length ? dbCategories : builtins
      const cat = effective.find((c) => c.name === categoryFilter)
      return cat && cat.type !== typeFilter ? 'all' : categoryFilter
    }
    // 后端无分类 + 选了支出分类 + 类型切到收入
    expect(resolve([], '服务器费用', 'income'), '应复位为 all').toBe('all')
    expect(resolve([], '服务器费用', 'expense'), '同类不复位').toBe('服务器费用')
    // 后端有分类时行为不变
    expect(resolve(builtins, '客户回款', 'expense')).toBe('all')
  })
})
