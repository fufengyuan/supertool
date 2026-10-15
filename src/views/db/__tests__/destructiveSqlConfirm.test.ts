import { describe, it, expect } from 'vitest'

/**
 * 「查询」编辑器里的**破坏性语句必须二次确认**。
 *
 * ## 回归背景（2026-10-15 浏览器实测）
 *
 * 在数据库 → 查询 编辑器里输入
 *
 *     DROP TABLE users
 *
 * 点「执行」后**表被真的删掉了**（随后查询报 `no such table: users`）。
 * 链路本身是"对的"：前端按 SQL 前缀分流，非只读走 `dbExecuteWrite` 写通道，
 * 而该命令后端 `requires_admin`，当时我是 admin 所以放行。
 * 问题在**界面完全没有"这是写操作"的提示** —— 用户以为在"查询"里试 SQL，
 * 结果不可逆地改了库。只读白名单拦不住它，因为它**根本没走只读通道**。
 *
 * ## 判定边界（反向同样重要）
 *
 * 只对**破坏性**语句确认。带 WHERE 的 INSERT/UPDATE 是日常操作，
 * 每次弹窗会让用户无脑点确认 —— 那样反而更危险，所以刻意不拦。
 *
 * ## 实现细节的坑
 *
 * 确认后回调会**重新进入** `doExecute`，所以必须带一个一次性凭证参数，
 * 否则**无限弹窗** —— 我第一版就漏了，靠读自己的 diff 才发现。
 */

const MODS = import.meta.glob('../DBManager.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(MODS)[0]

/** 与 DBManager.vue 中 `isDestructiveSql` 同源的判定 */
/** 与 `DBManager.vue` 同源：先剥注释，再按前缀判定。 */
const isDestructiveSql = (sql: string): boolean => {
  const stripped = sql.replace(/\/\*[\s\S]*?\*\//g, ' ').replace(/--[^\n]*/g, ' ')
  const s = stripped.trim().toUpperCase().replace(/\s+/g, ' ')
  if (/^(DROP|TRUNCATE)\b/.test(s)) {return true}
  if (/^DELETE\b/.test(s) && !/\bWHERE\b/.test(s)) {return true}
  if (/^UPDATE\b/.test(s) && !/\bWHERE\b/.test(s)) {return true}
  if (/^(ALTER|GRANT|REVOKE)\b/.test(s)) {return true}
  return false
}

describe('破坏性 SQL 判定', () => {
  it('破坏性语句需要确认', () => {
    for (const sql of [
      'DROP TABLE users',
      'drop index idx_a',
      'TRUNCATE TABLE orders',
      'DELETE FROM users',
      'UPDATE users SET score = 0',
      'ALTER TABLE users ADD COLUMN x INT',
      'REVOKE ALL ON db.* FROM app',
    ]) {
      expect(isDestructiveSql(sql), sql).toBe(true)
    }
  })

  /** ★ 反向：日常写操作**不该**弹窗（过度拦截会让用户无脑点确认） */
  it('日常写操作不误伤', () => {
    for (const sql of [
      'SELECT * FROM users LIMIT 10',
      'SHOW TABLES',
      'EXPLAIN SELECT 1',
      'DESC users',
      'INSERT INTO users(name) VALUES (\'x\')',
      'DELETE FROM users WHERE id = 3',
      'UPDATE users SET name = \'y\' WHERE id = 3',
    ]) {
      expect(isDestructiveSql(sql), sql).toBe(false)
    }
  })

  /** 注释开头不能被绕过（`-- x\nDROP TABLE t` 仍应判为破坏性） */
  it('注释/前导空白不能绕过判定', () => {
    expect(isDestructiveSql('  \n  DROP TABLE users')).toBe(true)
    expect(isDestructiveSql('-- c\nDROP TABLE users')).toBe(true)
    expect(isDestructiveSql('/* x */ DELETE FROM users')).toBe(true)
    expect(isDestructiveSql('/* x */ SELECT 1')).toBe(false)
  })

  it('源码里确实接了这个确认，且带一次性凭证防死循环', () => {
    expect(src, '读不到 DBManager.vue').toBeTruthy()
    const s = src!
    expect(s.includes('isDestructiveSql'), '应使用 isDestructiveSql 判定').toBe(true)
    expect(
      /if \(!confirmed && !isReadOnly && isDestructiveSql\(/.test(s),
      '确认分支必须带 `!confirmed` 凭证 —— 确认后回调会重新进入 doExecute，\n' +
        '不再判断一次就会**无限弹窗**（我第一版就漏了这个参数）。',
    ).toBe(true)
    expect(
      /async function doExecute\(sqlText: string, confirmed = false\)/.test(s),
      'doExecute 必须有 confirmed 参数（默认 false）',
    ).toBe(true)
    expect(
      /doExecute\(sqlText, true\)/.test(s),
      '确认回调必须以 confirmed=true 重新执行',
    ).toBe(true)
    // 必须真的剥注释（行注释与块注释），否则注释包裹的破坏性语句会绕过判定。
    const helper = s.slice(
      s.indexOf('function isDestructiveSql'),
      s.indexOf('function isDestructiveSql') + 900,
    )
    expect(helper, 'isDestructiveSql 必须剥掉行注释 `-- …`').toContain("replace(/--")
    expect(helper, 'isDestructiveSql 必须剥掉块注释 `/* … */`').toContain('/*')
  })
})
