/**
 * 开发工具「需联网」徽标的一致性测试（源码级）。
 *
 * ## 回归背景（2026-10-14 浏览器实测）
 *
 * `ToolPage.vue` 的 `offline` prop 默认值原本是 `false`，
 * 而 **34 个纯本地工具页都没有传这个 prop** —— 于是每个工具页都挂着
 * 「需联网」徽标，徽标完全失去意义。实测最讽刺的一例：
 * 「哈希计算」本地算出正确的 MD5/SHA1/SHA256，页面上却写着「需联网」。
 *
 * 只有 4 个真正联网的工具（接口调试 / WebSocket / IP查询 / ARM-HEX）
 * 显式传了 `:offline="false"` —— 而由于默认值就是 false，
 * 那 4 处显式传参其实是**冗余**的，这也掩盖了其余 34 处的缺失。
 *
 * 修复：把默认值翻转为 `true`（多数工具是本地），联网工具保留显式 `false`。
 *
 * ## 本测试锁什么
 *
 * 注册表 `DevToolRegistry.ts` 是「哪个工具是否需要联网」的**权威来源**
 * （首页筛选、搜索都靠它）。断言：
 *   ① 注册表标 `offline: false` 的工具，其组件必须显式传 `:offline="false"`
 *      —— 否则默认值一旦再被改动，联网工具会静默丢掉徽标（比误标更危险：
 *      用户不知道要联网，只会看到"点了没反应"）。
 *   ② 默认值必须是 `true`。
 */

import { describe, it, expect } from 'vitest'

const REGISTRY = import.meta.glob('../../views/devtools/DevToolRegistry.ts', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const TOOLS = import.meta.glob('../../views/devtools/tools/*.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const TOOL_PAGE = import.meta.glob('../../views/devtools/components/ToolPage.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

function relOf(key: string): string {
  const here = 'src/utils/__tests__'
  const parts = here.split('/')
  let ups = 0
  let rest = key
  while (rest.startsWith('../')) {
    ups++
    rest = rest.slice(3)
  }
  return [...parts.slice(0, Math.max(0, parts.length - ups)), rest].join('/')
}

function pick(map: Record<string, string>, matcher: (rel: string) => boolean): [string, string] | undefined {
  for (const [k, v] of Object.entries(map)) {
    if (matcher(relOf(k))) return [relOf(k), v]
  }
  return undefined
}

describe('开发工具「需联网」徽标', () => {
  const regEntry = pick(REGISTRY, r => r.endsWith('DevToolRegistry.ts'))
  const toolPageEntry = pick(TOOL_PAGE, r => r.endsWith('ToolPage.vue'))

  it('注册表与 ToolPage 都在扫描范围内（防 glob 写错导致空转）', () => {
    expect(regEntry, '未找到 DevToolRegistry.ts').toBeTruthy()
    expect(toolPageEntry, '未找到 ToolPage.vue').toBeTruthy()
    expect(Object.keys(TOOLS).length, '未扫到任何工具页').toBeGreaterThan(10)
  })

  it('ToolPage 的 offline 默认值必须是 true（多数工具纯本地）', () => {
    const raw = toolPageEntry![1]
    // 必须先剥掉注释：props 定义里的说明文字本身含 `offline` 字样，
    // 不剥离会先匹配到注释里的内容（我第一版就栽在这）。
    const src = raw
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/\/\/[^\n]*/g, '')
    // 注意实际文本是 `}>(), {`（defineProps 的泛型闭合 + 括号），不是 `}(), {`
    const def = src.match(/\)\s*,\s*\{[\s\S]*?offline:\s*(true|false)/)
    expect(def, '未找到 withDefaults 中的 offline 默认值').toBeTruthy()
    expect(
      def![1],
      '默认值必须是 true：34/39 工具是纯本地的，且它们的页面都不传这个 prop。' +
        '改成 false 会让所有本地工具误显示「需联网」（2026-10-14 实测到的缺陷）。',
    ).toBe('true')
  })

  it('注册表标 offline:false 的工具，组件必须显式传 :offline="false"', () => {
    const reg = regEntry![1]
    // 解析 { id: 'x', name: 'y', ..., offline: false, ... }
    const online = [...reg.matchAll(/\{\s*id:\s*'([^']+)',\s*name:\s*'([^']+)'.*?offline:\s*false/g)]
      .map(m => ({ id: m[1], name: m[2] }));
    expect(online.length, '注册表里应有 offline:false 的工具').toBeGreaterThan(0);

    const missing: string[] = []
    for (const { id, name } of online) {
      // 组件文件名与 id 的对应是模糊的（api_debugger → ApiDebugger.vue），
      // 用「工具名出现在 ToolPage 调用中」来定位，避免靠命名约定猜。
      // 名称比对要忽略空白：注册表写「IP地址查询」而页面写「IP 地址查询」
      // （工具页 name 常带空格美化），不归一会误报「未找到对应工具页」。
      const norm = (x: string) => x.replace(/\s+/g, '')
      const hit = Object.entries(TOOLS).find(([, src]) =>
        [...src.matchAll(/name="([^"]*)"/g)].some(m => norm(m[1]) === norm(name)))
      if (!hit) {
        missing.push(`${id}(${name}) 未找到对应工具页`)
        continue
      }
      if (!/(:offline="false"|offline="false")/.test(hit[1])) {
        missing.push(`${id}(${name}) 未显式传 :offline="false"`)
      }
    }
    expect(
      missing,
      '以下联网工具缺少显式声明。默认值已是 true，不显式传 false 会**丢掉**「需联网」' +
        `提示，用户不知道要联网只会看到"点了没反应"：\n  ${missing.join('\n  ')}`,
    ).toEqual([])
  })
})
