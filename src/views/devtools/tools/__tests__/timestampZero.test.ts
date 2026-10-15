import { describe, it, expect } from 'vitest'

/**
 * 时间戳 `0` 是**合法值**，不能当空值跳过。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 时间戳转换工具里输入 `0`，结果区**完全空白**；输入 `1` 则正常显示
 * `1970/01/01 08:00:01 星期: 星期四 时区: Asia/Shanghai (UTC+8)`。
 *
 * 根因是 `TimeTool.vue` 的 falsy 守卫：
 *
 *     if (!timestampInput.value) { dateOutput.value = ''; return }
 *
 * `timestampInput` 是 `ref<number | null>`，而 `0`（1970-01-01T00:00:00Z）
 * 是完全合法的时间戳 —— `!0` 为 true，于是 epoch 起点被判成"空输入"。
 * 用户查 epoch、查"时间戳 0 对应哪天"时会以为工具坏了。
 *
 * 判据：数字型输入框的空值判断只能用 `== null`（或 `=== null`）+
 * `Number.isNaN`，**绝不能用 `!x`**。字符串型（如日期输入）用 `!x` 是对的，
 * 所以不能无差别替换 —— 本测试只锁时间戳这一处。
 */

const FILES = import.meta.glob('../*.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.entries(FILES).find(([k]) => k.endsWith('/TimeTool.vue'))?.[1]

describe('时间戳 0 不被当空值', () => {
  it('读到 TimeTool.vue', () => {
    expect(src, '读不到 TimeTool.vue').toBeTruthy()
  })

  it('数字型 timestampInput 的守卫不得用 falsy 判断', () => {
    const s = src!
    // 定位 convertTsToDate
    const i = s.indexOf('function convertTsToDate')
    expect(i, '未找到 convertTsToDate').toBeGreaterThan(-1)
    const rest = s.slice(i + 1)
    const nxt = rest.indexOf('\nfunction ')
    const body = s.slice(i, nxt < 0 ? s.length : i + 1 + nxt)
    const code = body.split('\n').filter((l) => !l.trim().startsWith('//')).join('\n')

    expect(
      /if\s*\(\s*!timestampInput\.value\s*\)/.test(code),
      '不得用 `!timestampInput.value` 判空 —— `0` 是合法时间戳（1970-01-01T00:00:00Z），' +
        '`!0` 为 true 会让输入 0 时结果区空白（浏览器实测）。',
    ).toBe(false)
    expect(
      /timestampInput\.value\s*==\s*null|timestampInput\.value\s*===\s*null/.test(code),
      '应改用 `== null` 判空',
    ).toBe(true)
  })

  /** 反向：日期字符串输入用 `!x` 是正确的（空串才是空值），不能被误改 */
  it('日期字符串输入的 falsy 守卫保持原样', () => {
    const s = src!
    expect(
      /if\s*\(\s*!datetimeInput\.value\s*\)/.test(s),
      'datetimeInput 是字符串，空串才是空值，用 `!x` 正确 —— 不应被本修复波及。',
    ).toBe(true)
  })

  /** 复刻修复后的语义：0 必须产生结果 */
  it('0 与 1 都必须产出结果（语义复刻）', () => {
    const convert = (v: number | null) => {
      if (v == null || Number.isNaN(v)) {return ''}
      let ts = v
      if (ts < 1e12) {ts *= 1000}
      const d = new Date(ts)
      if (isNaN(d.getTime())) {return '错误: 无效的时间戳'}
      return `ISO: ${d.toISOString()}`
    }
    expect(convert(0), '0 必须产出结果').toBe('ISO: 1970-01-01T00:00:00.000Z')
    expect(convert(1)).toBe('ISO: 1970-01-01T00:00:01.000Z')
    expect(convert(null), 'null 才是空值').toBe('')
  })
})
