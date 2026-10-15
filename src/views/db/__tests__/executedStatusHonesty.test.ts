import { describe, it, expect } from 'vitest'

/**
 * 状态栏的「已执行: …」必须代表**真的执行完了**。
 *
 * ## 回归背景（2026-10-15 浏览器实测）
 *
 * `SqlEditor.vue::handleExecute` 原先在**点击执行的那一刻**就赋值：
 *
 *     executedSql.value = queryText   // ← 早于任何实际执行
 *     emit('execute', queryText)
 *
 * 于是三种"没执行"的情况都会显示「已执行」：
 *
 *   · 破坏性语句的确认框里点**取消** → 仍显示「已执行: DROP TABLE …」
 *   · 语法错误 / 后端报错 → 同样显示「已执行」
 *   · 非管理员被拦下 → 同样
 *
 * 实测现场：我取消了一条 `DROP TABLE orders`，界面却报"已执行"，
 * 直连 sqlite3 才确认表还在 —— 该文案会让人**误判数据已被破坏**。
 *
 * 修法：`handleExecute` 只把待执行语句暂存到 `pendingSql`；
 * 由 `recordExecution(time, rowCount, ok)` 在执行结束后写入，
 * 且 `ok=false` 时清空（不沿用上一条，避免"刚刚执行过"的错觉）。
 */

const MODS = import.meta.glob('../SqlEditor.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(MODS)[0]

describe('「已执行」文案必须诚实', () => {
  it('读到源码', () => {
    expect(src, '读不到 SqlEditor.vue').toBeTruthy()
  })

  it('handleExecute 不得直接写 executedSql', () => {
    const s = src!
    const fn = s.match(/function handleExecute\(\)[\s\S]*?\n\}/)
    expect(fn, '未找到 handleExecute').toBeTruthy()
    expect(
      fn![0].includes('executedSql.value ='),
      'handleExecute 里不得直接赋值 executedSql —— ' +
        '那会让"点了执行但被取消/失败"的语句也显示「已执行」。',
    ).toBe(false)
    expect(
      fn![0].includes('pendingSql ='),
      'handleExecute 应把语句暂存到 pendingSql，交给执行结束后写入',
    ).toBe(true)
  })

  it('recordExecution 支持 ok 参数并在失败时清空', () => {
    const s = src!
    const exp = s.match(/recordExecution:[\s\S]*?\n  \}/)
    expect(exp, '未找到 recordExecution').toBeTruthy()
    const body = exp![0]
    expect(body.includes('ok'), 'recordExecution 应接受 ok 参数').toBe(true)
    expect(
      /executedSql\.value\s*=\s*ok\s*\?/.test(body),
      '成功才写 executedSql；失败要清空（否则会沿用上一条造成错觉）',
    ).toBe(true)
  })

  it('调用方的失败分支必须传 ok=false', () => {
    const DB = import.meta.glob('../DBManager.vue', {
      query: '?raw', import: 'default', eager: true,
    }) as Record<string, string>
    const db = Object.values(DB)[0]!
    expect(db, '读不到 DBManager.vue').toBeTruthy()
    expect(
      /recordExecution\(execTime, 0, false\)/.test(db),
      '失败分支必须传 ok=false —— 否则语法错误也会被状态栏说成"已执行"。',
    ).toBe(true)
    expect(
      /recordExecution\(execTime, rows\.length\)/.test(db),
      '成功分支保持原调用（ok 默认 true）',
    ).toBe(true)
  })
})
