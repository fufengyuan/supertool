/**
 * `auditList` 的返回契约（源码级断言）。
 *
 * ## 回归背景（2026-10-14 浏览器实测）
 *
 * `AuditView.vue` 这样消费：
 *
 *     const res = await getTauriAPI().auditList(...)
 *     entries.value = res?.success ? (res.data ?? []) : []
 *
 * 但 `auditList` 走的是 `tauriCall`，其契约是
 * **「返回已解包的 data、失败抛错」** —— 不是 `{success, data}` 信封。
 * 于是 `res?.success` **恒为 undefined** → 永远走 `: []` 分支。
 *
 * 症状极具迷惑性：**API 直连返回 93 条，页面却显示「0 条记录」**，
 * 而且不报任何错（`?.` 与三元都安全求值）。vue-tsc 也看不出来
 * （返回类型是 `any`）。
 *
 * ## 本测试锁什么
 *
 * ① `auditList` 的实现必须继续走 `tauriCall`（保持解包契约）；
 * ② `AuditView.vue` **不得**再用 `res?.success` / `res.data` 的信封语法。
 *
 * 这是「跨层契约」类的检查：单看任一侧都合理，拼起来才错。
 */

import { describe, it, expect } from 'vitest'

// 用绝对 glob（从 src/views/audit/__tests__ 上溯到 src/ 再全量扫）
const FILES = import.meta.glob('/src/**/*.{ts,vue}', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

function pick(suffix: string): [string, string] {
  const hit = Object.entries(FILES).find(([k]) => k.endsWith(suffix))
  expect(hit, `未扫到 ${suffix}（glob 路径可能写错）`).toBeTruthy()
  return hit!
}

describe('auditList 的返回契约', () => {
  it('tauri-api 里 auditList 必须走 tauriCall（解包语义）', () => {
    const [, src] = pick('utils/tauri-api.ts')
    const m = src.match(/auditList:\s*async[^\n]*=>\s*([\s\S]{0,200}?)\n\s*[a-zA-Z]+:/)
    expect(m, '未找到 auditList 实现').toBeTruthy()
    expect(
      m![1],
      'auditList 应继续使用 tauriCall（返回已解包的 data）。' +
        '若改成 tauriInvoke，调用方就必须自己处理 {success,data} 信封，' +
        '而 AuditView.vue 是按解包语义写的。',
    ).toContain('tauriCall')
  })

  it('AuditView 不得用 {success, data} 信封语法解析 auditList 结果', () => {
    const [path, src] = pick('views/audit/AuditView.vue')
    // 允许注释里提到该反例（本文件注释就引用了 `res?.success`），先剥注释
    const code = src
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/(^|\s)\/\/[^\n]*/g, '$1')
    const bad: string[] = []
    if (/res\?\.success/.test(code)) bad.push('res?.success')
    if (/res\.data\s*\?\?/.test(code)) bad.push('res.data ??')
    expect(
      bad,
      `${path} 里仍在用信封语法 [${bad.join(', ')}]，而 auditList 走 tauriCall 已解包 —— ` +
        '这会让 `res?.success` 恒为 undefined，页面永远显示「0 条记录」',
    ).toEqual([])
  })

  it('扫描本身有效（防 glob 写错导致空转）', () => {
    expect(Object.keys(FILES).length).toBeGreaterThan(100)
  })
})
