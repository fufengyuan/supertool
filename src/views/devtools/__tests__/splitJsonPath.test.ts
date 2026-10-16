import { describe, it, expect } from 'vitest'
import { splitJsonPath } from '../toolUtils'

/**
 * `splitJsonPath` 必须**保留 `..`（递归下降）并跳过 `[ ]` 内的点**。
 *
 * ## 回归背景（2026-10-16 浏览器实测，本会话第 34 个缺陷）
 *
 * `JsonTool.vue` 原先用
 *
 * ```text
 * path.replace(/^\$/, '').split(/(?<!\.)\./)
 * ```
 *
 * 该正则的负向后视是「点前面不能是点」—— 于是 `$..price` 被切成
 * `[".price"]`（**只剩一个点**），而下游判断 `part.startsWith('..')`
 * **永远为假**，整个递归下降分支**从未执行过**。
 *
 * 实测后果：`$..price` / `$..author` / `$..x` 恒返回空。
 * 而 `$..author`、`$..price` 正是**这个工具自己的速查列表里的示例**
 * —— 用户点自己的示例拿不到结果，界面上还不报错。
 *
 * 我用 5 组输入验证过原判据「不可能产出以 `..` 开头的片段」：
 *
 * ```text
 * "$..price"  → [".price"]      "$..a.b"   → [".a","b"]
 * "$.x..y"    → ["x",".y"]      "$..[0]"   → [".[0]"]
 * "$..*"      → [".*"]
 * ```
 *
 * ## 为什么是逐字符扫描（而不是 split 变体）
 *
 * 两个约束必须同时满足：`..` 要与紧随键名**合并**成 `..key`；
 * 而 **`[ ]` 内的点不是分隔符**（`$.list[0].x` 里 `list[0]` 是一整段）。
 * 我第一版用 `split(/(\.\.)/) + reduce` 修补，**实测把
 * `$.store.book[*].author` 错切成一段、`$..a.b` 也切错** —— 所以
 * 「看起来能过几个用例」不算数，必须像下面这样把两类形态都钉住。
 */

describe('splitJsonPath：递归下降 + 括号内不切分', () => {
  /** ★ 核心：递归下降必须保留 `..` 前缀（原缺陷就死在这） */
  it('.. 递归下降', () => {
    expect(splitJsonPath('$..price')).toEqual(['..price'])
    expect(splitJsonPath('$..author')).toEqual(['..author'])
    expect(splitJsonPath('$..[0]')).toEqual(['..[0]'])
    expect(splitJsonPath('$..*')).toEqual(['..*'])
    // 递归 + 后续普通段
    expect(splitJsonPath('$..a.b')).toEqual(['..a', 'b'])
    expect(splitJsonPath('$..book..author')).toEqual(['..book', '..author'])
    // 中段递归
    expect(splitJsonPath('$.x..y')).toEqual(['x', '..y'])
  })

  /** ★ 核心：`[ ]` 内的点与括号本身不能导致错误切分 */
  it('普通路径与括号', () => {
    expect(splitJsonPath('$.store.book[*].author')).toEqual(['store', 'book[*]', 'author'])
    expect(splitJsonPath('$.list[0].x')).toEqual(['list[0]', 'x'])
    expect(splitJsonPath('$.a.b.c')).toEqual(['a', 'b', 'c'])
    expect(splitJsonPath('$.a')).toEqual(['a'])
  })

  /** 边界：$ 与 $.. 本身 */
  it('边界形态', () => {
    expect(splitJsonPath('$..')).toEqual(['..'])
    expect(splitJsonPath('$.')).toEqual([])
  })

  /**
   * ★ 反向钉住原缺陷形态：切分结果里**绝不能**出现以单个 `.` 开头的片段
   *   （`[".price"]` 正是原实现的产物，它让 `startsWith('..')` 永不成立）。
   */
  it('不得产出以单个点开头的片段', () => {
    const forms = ['$..price', '$..a.b', '$.x..y', '$..[0]', '$..*', '$.store.book[*].author']
    for (const f of forms) {
      for (const p of splitJsonPath(f)) {
        expect(
          p.startsWith('.') && !p.startsWith('..'),
          `${f} 切出了 "${p}" —— 单点前缀会让下游 startsWith('..') 判假，` +
            '正是原缺陷的形态。',
        ).toBe(false)
      }
    }
  })

  /**
   * ★ 端到端语义：模拟消费方的分支判断，证明递归下降分支现在可达。
   *   （只测切分本身还不够 —— 要证明 `startsWith('..')` 真的能成立。）
   */
  it('消费端的 startsWith("..") 分支现在可达', () => {
    const parts = splitJsonPath('$..price')
    expect(parts.some((p) => p.startsWith('..'))).toBe(true)
    // 原实现（正则切分）复现，证明它不可达
    const legacy = '$..price'.replace(/^\$/, '').split(/(?<!\.)\./).filter((p) => p !== '')
    expect(
      legacy.some((p) => p.startsWith('..')),
      '若旧写法也能产出 .. 开头的片段，本测试就失去了意义。',
    ).toBe(false)
  })
})
