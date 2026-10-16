import { describe, it, expect } from 'vitest'
import { baseConvert } from '../toolUtils'

/**
 * 进制转换必须**不丢精度**、且**不接受非法字符**。
 *
 * ## 现状（2026-16 浏览器实测 + 源码确认）
 *
 * `baseConvert` 里：
 *
 * ```text
 * if (fromBase <= 36) {
 *   bigInt = BigInt(parseInt(normalized, fromBase))   // ← 先经 JS number！
 * } else {
 *   bigInt = customParseBigInt(normalized, fromBase)  // 纯 BigInt，正确
 * }
 * ```
 *
 * 两个问题，都只在 base ≤ 36 这条路上：
 *
 * 1. **精度静默丢失**：`parseInt('9007199254740993', 10)` 得到的是
 *    number `9007199254740992`（2^53+1 不可表示），
 *    再 `BigInt()` 已经救不回来 —— **用户输入的数被悄悄改掉**。
 * 2. **尾部垃圾被忽略**：`parseInt('255xyz', 10)` 返回 `255`，
 *    非法输入被当成合法。
 *
 * base > 36 的路径没这些问题（自己逐字符解析并建字符表），
 * 所以这是**同一函数内两套实现的不对称**。
 */

describe('baseConvert：≤36 进制路径', () => {
  /** ★ 精度：超过 2^53 的输入必须原样保留 */
  it('超过 2^53 的十进制输入不丢精度', () => {
    // 2^53 + 1：JS number 装不下，BigInt 装得下
    expect(baseConvert('9007199254740993', 10, 10), '十进制往返必须等于输入').toBe('9007199254740993')
    expect(baseConvert('9007199254740993', 10, 2)).toBe(
      (9007199254740993n).toString(2),
    )
  })

  /** ★ 非法字符必须报错，而不是截断使用 */
  it('尾部非法字符不被静默忽略', () => {
    expect(baseConvert('255xyz', 10, 10)).toBe('错误: 无效的输入')
    expect(baseConvert('12 34', 10, 10)).toBe('错误: 无效的输入')
    expect(baseConvert('GG', 16, 10)).toBe('错误: 无效的输入')
    expect(baseConvert('8', 8, 10), '八进制里没有 8').toBe('错误: 无效的输入')
  })

  /** 正常路径与往返（这些现在就是对的，钉住防回归） */
  it('常用进制正确', () => {
    expect(baseConvert('255', 10, 2)).toBe('11111111')
    expect(baseConvert('255', 10, 8)).toBe('377')
    expect(baseConvert('255', 10, 16)).toBe('FF')
    expect(baseConvert('FF', 16, 10)).toBe('255')
    expect(baseConvert('11111111', 2, 10)).toBe('255')
  })

  /** 负数与 0 */
  it('负数与零', () => {
    expect(baseConvert('-255', 10, 16)).toBe('-FF')
    expect(baseConvert('0', 10, 2)).toBe('0')
  })

  /**
   * base > 36（自定义字母表）同样不丢精度。
   *
   * ⚠️ 这里**不能**写 `expect(baseConvert(x)).toBe(baseConvert(y))`
   *   —— 拿自己和自己比，实现全错也会通过（我第一版就是这样，自查发现的）。
   *   要断言的是**跨两条路径的往返等于原始输入**，基准是 BigInt 真值。
   */
  it('base>36 不丢精度（跨路径往返对 BigInt 真值）', () => {
    const src = '9007199254740993' // 2^53 + 1
    const in64 = baseConvert(src, 10, 64)
    expect(in64, '不应是错误').not.toContain('错误')
    expect(
      baseConvert(in64, 64, 10),
      '10 → 64 → 10 往返必须回到原数',
    ).toBe(src)
    // 与 BigInt 真值直接核对：二进制串本身应等于 BigInt 真值的 toString(2)
    // ⚠️ 不要用 `BigInt(二进制串)` 再 toString —— BigInt('1000...') 会**按十进制**
    //    解析那串 0/1，我第一版就这么错过（这是我自己测试的 bug，不是实现的）。
    expect(baseConvert(src, 10, 2)).toBe((9007199254740993n).toString(2))
  })

  /** base > 36 的负数（原实现在这条路上会直接报错） */
  it('base>36 支持负数', () => {
    expect(baseConvert('-255', 10, 64)).toBe('-3/')
  })

  /** 越界进制 */
  it('进制越界给明确错误', () => {
    expect(baseConvert('10', 1, 10)).toBe('错误: 支持 2-64 进制')
    expect(baseConvert('10', 10, 65)).toBe('错误: 支持 2-64 进制')
  })
})
