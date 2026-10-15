import { describe, it, expect } from 'vitest'

/**
 * 周报导出的**下载文件名**必须同时满足两件事
 * （2026-10-15 浏览器实测发现；实测方式：临时替换
 *  `HTMLAnchorElement.prototype.click` 截获 `download` 的值）。
 *
 * ① **不含 `/`**：原实现把界面用的 `formatDate()`
 *    （`toLocaleDateString('zh-CN')` → `2026/10/12`）直接拼进 `a.download`，
 *    于是下载名变成
 *
 *        weekly_report_2026/10/12_2026/10/18.doc
 *
 *    `/` 是路径分隔符 —— 浏览器会把前缀当目录、实际落盘名与预期不符，
 *    部分平台直接失败。
 *
 * ② **与界面显示的日期一致（本地日期）**：修 ① 时不能简单写
 *    `String(v).slice(0, 10)`：`weekStart` 存的是 UTC ISO
 *    （`2026-10-11T16:00:00.000Z`），截前 10 位得到 **UTC 的 10-11**，
 *    而界面显示 **本地的 10-12**，用户会看到"文件名和页面对不上"。
 *    正确做法：先走**同一个** `formatDate`，再把分隔符换掉。
 *
 * ⚠️ 断言只写"不变量"，**不写死日期**：组件的 `formatDate` 不传 `timeZone`，
 * 结果取决于运行环境时区；写死日期会在别的时区 / CI 上随机变红
 * （本会话刚修过一个时序脆弱测试，不再制造第二个）。
 */

/** 与 `WeeklyReport.vue` 同源的实现（同样**不传** timeZone）。 */
const formatDate = (date: unknown) => {
  if (!date) {return ''}
  return new Date(date as string).toLocaleDateString('zh-CN')
}

const fileDate = (v: unknown) => formatDate(v).replace(/\//g, '-')

const mkName = (start: unknown, end: unknown, ext: string) =>
  `weekly_report_${fileDate(start)}_${fileDate(end)}.${ext}`

describe('周报导出文件名', () => {
  const WEEK_START = '2026-10-11T16:00:00.000Z'
  const WEEK_END = '2026-10-18T15:59:59.999Z'

  /** ① 核心：文件名里不得出现路径分隔符。 */
  it('不含路径分隔符', () => {
    for (const ext of ['md', 'doc']) {
      const name = mkName(WEEK_START, WEEK_END, ext)
      expect(name).not.toContain('/')
      // 整名只允许一个 `.`（扩展名前那个），避免被当目录拆分
      expect((name.match(/\./g) || []).length).toBe(1)
      expect(name.endsWith(`.${ext}`)).toBe(true)
    }
  })

  /**
   * ② 核心不变量：文件名日期必须由**界面同一个**显示函数派生。
   * 与运行时区无关，因此能锁死"只截 ISO 前 10 位"这类错误修法。
   */
  it('与界面显示同源', () => {
    for (const v of [
      WEEK_START,
      WEEK_END,
      '2026-01-01T00:00:00.000Z',
      '2026-12-31T23:59:59.999Z',
    ]) {
      expect(fileDate(v)).toBe(formatDate(v).replace(/\//g, '-'))
    }
  })

  /**
   * ③ 反向锁：证明"直接截 ISO 前 10 位"在**非 UTC 时区**是另一种（错的）结果。
   * 用 `it.skipIf` 跳过 UTC 环境，避免在 CI 上随机变红。
   */
  const offsetMinutes = -new Date(WEEK_START).getTimezoneOffset()
  it.skipIf(offsetMinutes === 0)('截 ISO 前 10 位会错一天（非 UTC 环境）', () => {
    const naive = String(WEEK_START).slice(0, 10)
    const shown = formatDate(WEEK_START).replace(/\//g, '-')
    expect(naive).not.toBe(shown)
    // 文件名应取"显示"的那个值，而不是 ISO 前缀
    expect(fileDate(WEEK_START)).toBe(shown)
  })

  it('空值不炸（沿用 formatDate 的空串行为）', () => {
    expect(fileDate(undefined)).toBe('')
    expect(fileDate(null)).toBe('')
    expect(fileDate('')).toBe('')
  })

  /**
   * ★ **源码级**断言：上面几条用的是"复刻实现"，只要两边一起改就永远绿
   * （我实测验证过这个盲区：把测试里的 `fileDate` 和源码一起改成
   * `String(v).slice(0, 10)`，4 条全过）。
   * 所以这里直接读**组件源码**，锁住两件事：
   *   ① 组件的 `fileDate` 必须**经由** `formatDate`（而不是截 ISO）；
   *   ② 两处 `a.download` 都必须用 `fileDate`，不得再出现 `formatDate`。
   * 这是本仓库既有范式（`include_str!` + 切掉 `#[cfg(test)]` 之后的源码断言）。
   */
  it('组件源码必须经由 formatDate 派生文件名', () => {
    // 用 Vite 的 `import.meta.glob` 取源码文本，**不用 `node:fs`** ——
    // 本项目 tsconfig 未启用 node 类型，`node:fs` / `__dirname` 会报
    // TS2591 / TS2304 并让 `pnpm build` 直接失败（我就踩了，
    // 范式见 `src/utils/__tests__/frontendCommandCoverage.test.ts` 的注释）。
    const mods = import.meta.glob('../WeeklyReport.vue', {
      query: '?raw',
      import: 'default',
      eager: true,
    }) as Record<string, string>
    const src = Object.values(mods)[0]
    expect(src, '读不到 WeeklyReport.vue 源码（glob 路径写错？）').toBeTruthy()

    const decl = src!.match(/const fileDate\s*=\s*\([^)]*\)\s*=>\s*([^\n]+)/)
    expect(decl, 'WeeklyReport.vue 里应存在 fileDate 声明').toBeTruthy()
    const body = decl![1]
    expect(body, 'fileDate 必须经由 formatDate 派生（与界面显示同源）').toContain('formatDate(')
    expect(body, 'fileDate 不得直接截 ISO 前 10 位（会得到 UTC 日期，与界面差一天）').not.toContain('slice(0, 10)')

    const downloads = src!.match(/a\.download\s*=\s*[^\n]+/g) || []
    expect(downloads.length, '应有两处导出（Markdown / Word）').toBeGreaterThanOrEqual(2)
    for (const line of downloads) {
      expect(line, `导出文件名不得直接用 formatDate（含 "/"）：${line.trim()}`).not.toContain('formatDate(')
      expect(line, `导出文件名必须用 fileDate：${line.trim()}`).toContain('fileDate(')
    }
  })
})
