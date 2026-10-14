/**
 * Nginx 管理页：`tabComponentMap` 与 `MODULE_MAP` 必须**逐一对应**。
 *
 * ## 回归背景（2026-10-14 浏览器实测）
 *
 * 点开 Nginx 的「静态站点」tab，页面显示：
 *
 *     子页面 WwwPage.vue 加载失败
 *
 * 根因不是组件缺失（`WwwPage.vue` / `NginxLogPage.vue` 文件都在），
 * 而是两张表不同步：
 *
 *     tabComponentMap : 12 个条目（声明"这个 tab 用哪个组件"）
 *     MODULE_MAP      : 10 个条目（声明"怎么加载这个组件"）
 *
 * 少的那两个 → `MODULE_MAP[fileName]` 为 undefined →
 * 抛 `Unknown component: WwwPage.vue` → 被 catch 标成 'error'。
 *
 * ## 为什么这不是 Web 端特有问题
 *
 * 两个 map 都在同一个 `.vue` 里，与运行环境无关 ——
 * **桌面端同样打不开这两个 tab**。
 *
 * ## 为什么值得专门锁
 *
 * 这类"两张表要一致"的结构，新增 tab 时**只会改一处**（通常是声明表），
 * 而错误只在用户点到那个 tab 时才出现，且文案（"加载失败"）
 * 会让人误以为是环境/网络问题。本会话已多次遇到同型模式
 * （CLAUDE.md 第 19/20 条：同一事实两处定义必然漂移）。
 */

import { describe, it, expect } from 'vitest'

const FILES = import.meta.glob('/src/views/nginx/NginxManager.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

function source(): string {
  const hit = Object.entries(FILES).find(([k]) => k.endsWith('NginxManager.vue'))
  expect(hit, '未扫到 NginxManager.vue（glob 路径可能写错）').toBeTruthy()
  return hit![1]
}

/** 从 `tabComponentMap` 抽出声明的组件文件名。 */
function declared(): Set<string> {
  const src = source()
  const block = src.match(/const tabComponentMap\s*=\s*\{([\s\S]*?)\n\}/)
  expect(block, '未找到 tabComponentMap').toBeTruthy()
  return new Set([...block![1].matchAll(/:\s*'([\w.]+\.vue)'/g)].map((m) => m[1]))
}

/** 从 `MODULE_MAP` 抽出已登记 loader 的组件文件名。 */
function loaded(): Set<string> {
  const src = source()
  // 注意 MODULE_MAP 带类型标注（`const MODULE_MAP: Record<string, () => Promise<any>> = {`），
  // 所以不能只匹配 `MODULE_MAP = {`（我第一版就卡在这）。
  // 用非贪婪 `.*?` 而不是 `[^=]*`：类型标注 `Record<string, () => Promise<any>>`
  // 里自带 `=>`，任何"排除等号"的写法都会在它前面截断（我上一版就卡在这）。
  const block = src.match(/const MODULE_MAP\s*:[\s\S]*?=\s*\{([\s\S]*?)\n\s{4}\}/)
  expect(block, '未找到 MODULE_MAP').toBeTruthy()
  return new Set([...block![1].matchAll(/'([\w.]+\.vue)'\s*:\s*\(\)\s*=>\s*import/g)].map((m) => m[1]))
}

describe('Nginx tab 组件表', () => {
  it('扫描本身有效（防正则失效导致空转）', () => {
    expect(declared().size, 'tabComponentMap 条目过少').toBeGreaterThan(8)
    expect(loaded().size, 'MODULE_MAP 条目过少').toBeGreaterThan(8)
  })

  it('每个声明的 tab 组件都必须有对应的 loader', () => {
    const missing = [...declared()].filter((f) => !loaded().has(f)).sort()
    expect(
      missing,
      '以下组件在 tabComponentMap 里声明了、但 MODULE_MAP 没有登记 loader ——\n' +
        '点开对应 tab 会显示「子页面 xxx 加载失败」（与运行环境无关，桌面端同样打不开）。\n' +
        '缺：' + missing.join(', '),
    ).toEqual([])
  })

  it('不得存在多余的 loader（登记了却没有任何 tab 使用）', () => {
    const extra = [...loaded()].filter((f) => !declared().has(f)).sort()
    expect(extra, `MODULE_MAP 里有多余条目（没有 tab 引用）：${extra.join(', ')}`).toEqual([])
  })
})
