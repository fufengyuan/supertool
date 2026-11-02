import { describe, it, expect } from 'vitest'
import sfc from '../LogAggregator.vue?raw'

/**
 * 模板里不能出现 JS 模板字面量语法 —— Vue 模板只认 {{ }} 插值。
 *
 * ## 回归背景（2026-11-02，用户截图）
 *
 * 「按天命中统计」表头把 ${summaryTotal} / ${summaryRows.length} 原样打在了界面上：
 * 补丁在**文本节点**里写成了 JS 模板字符串，而模板编译器不认这个语法，直接当文本输出。
 * 这类错误 vue-tsc 不会报（模板是运行期编译的），只能靠肉眼看截图 —— 所以用测试兜住。
 *
 * 判据：去掉所有标签/属性、再去掉合法的 `{{ }}` 插值后，文本里不该再有 ${。
 * （属性表达式里用模板字面量是合法的，例如 :style="`...`"，所以要先剥标签。）
 */
describe('LogAggregator 模板语法', () => {
  const template = sfc.slice(0, sfc.indexOf('<script'))

  it('文本节点里没有 ${} 模板字面量残留', () => {
    const textOnly = template
      .replace(/<[^>]*>/g, ' ')
      .replace(/\{\{[\s\S]*?\}\}/g, ' ')

    const offenders = sfc
      .split('\n')
      .map((line, i) => ({ i: i + 1, line }))
      .filter((x) => x.line.includes('${'))
      .slice(0, 3)

    expect(
      textOnly.includes('${'),
      '模板文本节点里出现了 ${}，Vue 不会插值、会原样显示。可疑行：' +
        offenders.map((x) => x.i + ': ' + x.line.trim().slice(0, 80)).join(' | '),
    ).toBe(false)
  })
})
