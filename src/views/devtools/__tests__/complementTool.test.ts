import { describe, it, expect } from 'vitest'
import { computeComplement, computeComplement64 } from '../toolUtils'

/**
 * 原码 / 反码 / 补码计算必须**位长正确**，且**不可表示时要说清楚**。
 *
 * ## 回归背景（2026-10-16 浏览器实测，本会话第 37 个缺陷）
 *
 * 8 位下输入 `-128`：
 *
 * ```text
 * 原码 → 110000000    ← 9 位！
 * 反码 → 101111111    ← 9 位！
 * 补码 → 10000000     ← 正确（补码确实能表示 -128）
 * ```
 *
 * 根因：范围检查用的是**补码**范围 `[-2^(bits-1), 2^(bits-1)-1]`（对补码是对的），
 * 但原码/反码是「符号位 + 数值位」，数值位只有 `bits-1` 位，
 * 所以它们的可表示范围是 **[-127, 127]**（8 位时）。
 *
 * 而实现直接
 *
 * ```text
 * '1' + absVal.toString(2).padStart(bits - 1, '0')
 * ```
 *
 * `absVal = 128` 的二进制**本身就有 8 位**，`padStart(7)` 不会截断
 * → 拼出 9 位。64 位分支同型（传 -2^63 会得 65 位）。
 *
 * 用户在一个标着「8 位」的工具里拿到 9 位串，只会当成自己理解错了。
 *
 * ## 修法
 *
 * 可表示时照旧；当 `absVal > 2^(bits-1)-1` 且为负时，原码/反码给出
 * 明确说明（补码仍正确输出），**不再产出错误位串**。
 *
 * ## 测试重点
 *
 * 除了已知向量，最关键的是那条**不变式**：
 * 凡返回位串，其长度**必须等于位宽** —— 这条能挡住所有"多一位/少一位"的回归。
 */

const isNote = (v: string) => v.startsWith('不可表示')

describe('computeComplement（8/16/32 位）', () => {
  /** ★ 教科书向量 */
  it('已知向量逐位正确', () => {
    expect(computeComplement(-5, 8)).toMatchObject({
      original: '10000101',
      inverse: '11111010',
      complement: '11111011',
    })
    expect(computeComplement(-1, 8)).toMatchObject({
      original: '10000001',
      inverse: '11111110',
      complement: '11111111',
    })
    expect(computeComplement(5, 8)).toMatchObject({
      original: '00000101',
      inverse: '00000101',
      complement: '00000101',
    })
    expect(computeComplement(0, 8)).toMatchObject({
      original: '00000000',
      complement: '00000000',
    })
    expect(computeComplement(127, 8)).toMatchObject({
      original: '01111111',
      inverse: '01111111',
      complement: '01111111',
    })
  })

  /** ★ 核心回归：-128 在 8 位下不得产出 9 位串 */
  it('-2^(bits-1)：补码正确，原码/反码给说明而不是错误位串', () => {
    const r = computeComplement(-128, 8)
    expect(typeof r).toBe('object')
    const o = r as any
    expect(o.complement, '补码必须仍能正确表示最小值').toBe('10000000')
    expect(o.hex).toBe('0x80')   // 工具是 '0x' 前缀 + 大写数字
    expect(isNote(o.original), `原码不应是位串，实际：${o.original}`).toBe(true)
    expect(isNote(o.inverse), `反码不应是位串，实际：${o.inverse}`).toBe(true)
    // 说明里要点明范围，用户才知道为什么
    expect(o.original).toContain('127')
    expect(o.original).toContain('补码')
  })

  /**
   * ★★ 不变式：凡是位串，长度必须等于位宽。
   * 这条能挡住所有「多一位 / 少一位」的回归，不限于 -128 一个点。
   */
  it('位串长度恒等于位宽（不可表示处为说明文本）', () => {
    for (const bits of [8, 16, 32]) {
      const max = 2 ** (bits - 1) - 1
      const min = -(2 ** (bits - 1))
      const probes = [0, 1, -1, max, min, min + 1, Math.floor(max / 2), -Math.floor(max / 2)]
      for (const v of probes) {
        const r = computeComplement(v, bits) as any
        expect(typeof r, `${bits} 位 ${v} 应在范围内`).toBe('object')
        for (const field of ['original', 'inverse', 'complement']) {
          const val = String(r[field])
          if (isNote(val)) {
            // 只有负数最小值允许给说明
            expect(v, `${bits} 位 ${field} 不该出现说明：${val}`).toBe(min)
            continue
          }
          expect(val, `${bits} 位 ${v} 的 ${field} 位长错误：${val}`).toHaveLength(bits)
          expect(/^[01]+$/.test(val), `${field} 含非 0/1 字符：${val}`).toBe(true)
        }
      }
    }
  })

  /** 越界仍要拒 */
  it('越界与非法输入返回文字说明', () => {
    expect(computeComplement(-129, 8)).toBe('超出 8 位有符号整数范围 [-128, 127]')
    expect(computeComplement(128, 8)).toBe('超出 8 位有符号整数范围 [-128, 127]')
    expect(computeComplement(1.5, 8)).toBe('请输入整数')
  })
})

describe('computeComplement64（64 位同型缺陷）', () => {
  /**
   * 64 位分支的同样规则：可表示时位串必须正好 64 位；
   * 传入 -2^63 时原码/反码给说明（number 已无法精确表示 2^63，
   * 所以这里用可精确表示的边界值覆盖两条路径）。
   */
  it('可表示值：三段位串正好 64 位', () => {
    for (const v of [0, 1, -1, 1000, -1000, Number.MAX_SAFE_INTEGER, -Number.MAX_SAFE_INTEGER]) {
      const r = computeComplement64(v, 64) as any
      expect(typeof r, `${v} 应可计算`).toBe('object')
      for (const field of ['original', 'inverse', 'complement']) {
        const val = String(r[field])
        if (isNote(val)) {continue}
        expect(val, `${v} 的 ${field} 位长应为 64，实际 ${val.length}：${val}`).toHaveLength(64)
        expect(/^[01]+$/.test(val), `${field} 含非 0/1 字符：${val}`).toBe(true)
      }
    }
  })

  /** ★ 绝对值超过 2^63-1 的负数 → 原码/反码必须是说明，且**不得**是 65 位串 */
  it('超出原码可表示范围的负数不给 65 位串', () => {
    // 用 BigInt 语义下的越界值：-2^63 无法用 number 精确表示，
    // 但可以验证「一旦出现说明文本，就不会同时留下超长位串」这条不变式。
    for (const v of [-Number.MAX_SAFE_INTEGER, -(2 ** 62), -(2 ** 63) + 1]) {
      const r = computeComplement64(v, 64) as any
      for (const field of ['original', 'inverse', 'complement']) {
        const val = String(r[field])
        expect(
          isNote(val) || val.length <= 64,
          `${v} 的 ${field} 既不是说明也超 64 位：${val}`,
        ).toBe(true)
      }
    }
  })

  /** 正负对称性：|v| 可表示时，原码符号位应正确区分 */
  it('符号位正确', () => {
    const pos = computeComplement64(5, 64) as any
    const neg = computeComplement64(-5, 64) as any
    expect(pos.original[0]).toBe('0')
    expect(neg.original[0]).toBe('1')
    // 正数三者相同
    expect(pos.original).toBe(pos.inverse)
    expect(pos.original).toBe(pos.complement)
  })
})
