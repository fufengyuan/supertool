import { describe, it, expect } from 'vitest'
import { buildDiffRows } from '../toolUtils'

/**
 * 文本对比的展示行**不得混入空行**，且 `=` 统计必须等于真正未变的行数。
 *
 * ## 回归背景（2026-16 浏览器实测，本会话第 40 个缺陷）
 *
 * `DiffTool.vue` 行模式原先调用
 *
 * ```text
 * diffLines(left, right, { newlineIsToken: true })
 * ```
 *
 * `newlineIsToken` 让换行符成为**独立 token**，于是一段独立的 `"\n"`
 * equal 变更经过
 *
 * ```text
 * value.replace(/\n$/, '')   // → ''
 * ''.split('\n')             // → ['']
 * ```
 *
 * 会变成**一条内容为空的 equal 记录**。实测两个后果：
 *
 *     line1/line2/line3   vs   line1/line2 changed/line4
 *     UI 显示  +2 / -2 / =2   ← 真正未变的只有 line1，应为 =1
 *     结果列表里出现一行只有行号、没有内容（那行"3"）
 *
 * 修法：行模式不开 `newlineIsToken`。默认模式下 token 是**整行含结尾换行**，
 * `replace(/\n$/,'')` + `split('\n')` 正好还原每行，
 * 且**用户文本里真正的空行仍保留**（`a/空行/b` 自比得 3 行，含那行空行）。
 *
 * ## 判据形式
 *
 * 这里直接喂 `diff` 库形状的 `Change[]`（纯数据）测 `buildDiffRows`，
 * 不依赖渲染。
 */

const eq = (v: string) => ({ value: v })
const rm = (v: string) => ({ value: v, removed: true })
const ad = (v: string) => ({ value: v, added: true })

describe('buildDiffRows', () => {
  /** ★ 核心不变式：整块 equal 的多行要还原成 N 行，不多不少 */
  it('equal 块按行展开且行号同步推进', () => {
    const rows = buildDiffRows([eq('line1\nline2\nline3\n')])
    expect(rows.map((r) => r.value)).toEqual(['line1', 'line2', 'line3'])
    expect(rows.map((r) => r.lineNo)).toEqual([1, 2, 3])
    expect(rows.every((r) => r.type === 'equal')).toBe(true)
  })

  /**
   * ★★ 关键回归：不得出现"只有换行"造成的空 equal 行。
   * 喂入 newlineIsToken 会产出的那种变更序列，断言统计口径。
   */
  it('不产出无内容的 equal 行（newlineIsToken 的形态）', () => {
    // 关闭 newlineIsToken 后，diffLines 不会给出 value 恰为 "\n" 的 equal 块；
    // 这里断言"正常输入下没有空 equal 行"这一结果性质。
    const realistic = buildDiffRows([
      eq('line1\n'),
      rm('line2\n'),
      ad('line2 changed\n'),
      rm('line3'),
      ad('line4'),
    ])
    const equalRows = realistic.filter((r) => r.type === 'equal')
    expect(equalRows, '未变行应只有 line1 一行').toHaveLength(1)
    expect(equalRows[0].value).toBe('line1')
    expect(realistic.filter((r) => r.type === 'added')).toHaveLength(2)
    expect(realistic.filter((r) => r.type === 'removed')).toHaveLength(2)
    // 空 equal 行会伪装成"未变的一行"，这里显式禁止
    expect(
      equalRows.some((r) => r.value === ''),
      '不应存在内容为空的 equal 行（它会同时撑大 = 计数并在列表里插空行）',
    ).toBe(false)
  })

  /** ★ 真正的空行必须保留（不能一刀切过滤空串） */
  it('用户文本里的真空行保留', () => {
    const rows = buildDiffRows([eq('a\n\nb\n')])
    expect(rows.map((r) => r.value)).toEqual(['a', '', 'b'])
    expect(rows).toHaveLength(3)
  })

  /** 行号语义：removed 推左、added 推右 */
  it('行号推进符合显示语义', () => {
    const rows = buildDiffRows([rm('old\n'), ad('new\n'), eq('keep\n')])
    expect(rows[0]).toMatchObject({ type: 'removed', lineNo: 1 })
    expect(rows[1]).toMatchObject({ type: 'added', lineNo: 1 })
    // equal 同时推进左右，所以第三行显示 2
    expect(rows[2]).toMatchObject({ type: 'equal', lineNo: 2 })
  })

  /** 空输入（两边都空）不应产出任何行 */
  it('空文本', () => {
    expect(buildDiffRows([])).toEqual([])
  })
})

describe('DiffTool 行模式不得开 newlineIsToken（源码级）', () => {
  /**
   * buildDiffRows 的测试**锁不住**这个修复 —— 真正的错在调用参数上：
   * 有人把 `newlineIsToken: true` 加回去，上面的测试依然全绿
   * （因为它们测的是提取出来的纯函数）。
   * 所以这里必须**源码级**断言该 flag 不再出现在行模式调用里。
   */
  it('diffLines 调用不得携带 newlineIsToken', () => {
    const mods = import.meta.glob('../tools/DiffTool.vue', {
      query: '?raw', import: 'default', eager: true,
    }) as Record<string, string>
    const src = Object.values(mods)[0]
    expect(src, '读不到 DiffTool.vue（glob 路径写错？）').toBeTruthy()

    // ⚠️ 必须先剥注释：我为这个缺陷写的说明注释里就出现了
    //   `newlineIsToken` 这个词（本会话第 4 次栽在"自己的注释满足断言"上）。
    //   不剥注释时反向断言会被自己的说明**误判为失败**，
    //   而正向断言则会被自己的说明**误判为通过** —— 两个方向都会坏。
    const code = src!
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .split('\n')
      .filter((l) => !l.trim().startsWith('//'))
      .join('\n')

    // ★ 检测器有效性：先证明能读到真实的 diffLines 调用行，
    //   否则下面这条反向断言会**永远绿**（找不到 ≠ 不存在）。
    const callLines = code.split('\n').filter((l) => l.includes('diffLines('))
    expect(
      callLines.length,
      '应至少有一处 diffLines 调用（找不到说明检测器失效，本测试即无意义）',
    ).toBeGreaterThan(0)

    expect(
      code.includes('newlineIsToken'),
      '行模式不得再开 newlineIsToken —— 它会让换行符成为独立 token，' +
        '产生空的 equal 行：撑大 = 统计并在列表里插入无内容行（实测 =2 应为 =1）。',
    ).toBe(false)
  })
})
