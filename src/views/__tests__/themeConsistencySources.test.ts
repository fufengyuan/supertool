import { describe, it, expect } from 'vitest'

/**
 * 页面视觉一致性（2026-11-12「每个页面都要对齐」）。
 *
 * 两类问题在这里锁死：
 *  1. **浅色专用色**：`bg-*-100` + `text-*-800` 这类徽章在深色主题下是白底浅字。
 *     要么改成语义 token（success/info/warning/error），要么必须带 `dark:` 兜底。
 *  2. **页面级窄容器**：各页自带 `max-w-4xl mx-auto` 会让页面标题/内容的左边缘
 *     与其它页错位；宽度统一由 `src/styles.css` 的 `main > :not(.fixed)` 收口。
 *
 * CSS 文件本身经 Vite 管线后 `?raw` 读到空串，因此 CSS 侧断言在
 * `scripts/theme_guard.py`；本文件只校验组件源码。
 */

function pick(mods: Record<string, string>, label: string): string {
  const src = Object.values(mods)[0]
  if (!src) {throw new Error(`读不到源码：${label}`)}
  return src
}

const API_DEBUGGER = pick(
  import.meta.glob('../devtools/tools/ApiDebugger.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'ApiDebugger.vue'
)
const LAN_USERS = pick(
  import.meta.glob('../lan/LanUsers.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'LanUsers.vue'
)
const CHAT_INPUT = pick(
  import.meta.glob('../lan/ChatInput.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'ChatInput.vue'
)
const DEPLOY_PANEL = pick(
  import.meta.glob('../cicd/DeployPanel.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'DeployPanel.vue'
)

const ALIGNED_PAGES: Record<string, string> = {
  'settings/SettingsView.vue': pick(
    import.meta.glob('../settings/SettingsView.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
    'SettingsView.vue'
  ),
  'misc/MoreToolsHub.vue': pick(
    import.meta.glob('../misc/MoreToolsHub.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
    'MoreToolsHub.vue'
  ),
  'git/GitRepoList.vue': pick(
    import.meta.glob('../git/GitRepoList.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
    'GitRepoList.vue'
  ),
  'devtools/DevTools.vue': pick(
    import.meta.glob('../devtools/DevTools.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
    'DevTools.vue'
  ),
  'devtools/components/ToolPage.vue': pick(
    import.meta.glob('../devtools/components/ToolPage.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
    'ToolPage.vue'
  ),
}

describe('深色主题：浅色专用色必须有语义 token 或 dark: 兜底', () => {
  it('ApiDebugger 的请求方法徽章使用语义色（不再是 bg-*-100 / text-*-800）', () => {
    expect(API_DEBUGGER, '应使用语义 token').toContain('bg-success/15')
    expect(API_DEBUGGER, '不应再出现浅色 pastel 徽章').not.toMatch(/bg-(green|blue|yellow|red|indigo|gray)-(50|100)\b/)
    expect(API_DEBUGGER, '删除按钮 hover 不应再用 bg-red-100').not.toContain('hover:bg-red-100')
  })

  it('局域网面板不再依赖固定白色叠层（浅色主题下会不可见）', () => {
    for (const [name, src] of [['LanUsers.vue', LAN_USERS], ['ChatInput.vue', CHAT_INPUT]] as const) {
      expect(src, `${name} 应改用 bg-base-content/* 主题 token`).not.toMatch(/bg-white\/\d+/)
    }
  })
})

describe('页面宽度：不再有页面级窄容器（统一由 main > :not(.fixed) 收口）', () => {
  for (const [name, src] of Object.entries(ALIGNED_PAGES)) {
    it(`${name} 不含 max-w-* mx-auto`, () => {
      expect(src, `${name} 的页面级窄容器会让左边缘与其它页错位`).not.toMatch(/max-w-[\w[\]-]+\s+mx-auto/)
    })
  }
})

describe('CICD 部署历史行：宽屏/窄屏都要单行对齐', () => {
  it('名称可截断、分支/时间不换行、回滚按钮不被挤压', () => {
    expect(DEPLOY_PANEL, '配置名应 truncate 保持单行').toContain('truncate max-w-[240px]')
    expect(DEPLOY_PANEL, '时间不得换行').toMatch(/whitespace-nowrap[^>]*>\{\{ formatDate/)
    expect(DEPLOY_PANEL, '回滚按钮不得被 flex 挤压换行').toContain('ml-auto shrink-0 whitespace-nowrap')
  })
})
