import { describe, it, expect } from 'vitest'

/**
 * 侧栏导航必须走 i18n，**不得硬编码中文**。
 *
 * ## 回归背景（2026-10-15 浏览器实测）
 *
 * 设置页把语言切到 English 后，正文已英文化
 * （`Settings / General / Notifications / Theme`），但**侧栏与分组标题仍是中文**
 * （`业务`、`运维`、`开发`、`安全`、`综合看板`、`日志聚合`…）。
 *
 * 查证：`en.ts` 里**已有** `nav.business` / `nav.ops` / `nav.devToolsGroup` /
 * `nav.security` 等键 —— 说明不是"没翻译"，而是 `MainLayout.vue` 里
 * `label: '综合看板'` 这类**硬编码**没用 i18n。
 *
 * 同时模板里的四个分组标题（`>业务</span>`）也是硬编码，
 * 而 `groupLabels` 这个映射当时**根本没被模板使用**（死代码）。
 */

const MAIN = import.meta.glob('../MainLayout.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(MAIN)[0]

describe('侧栏导航 i18n', () => {
  it('读到源码', () => {
    expect(src, '读不到 MainLayout.vue').toBeTruthy()
  })

  it('引入了 useI18n', () => {
    expect(src!.includes("from 'vue-i18n'"), '应引入 vue-i18n').toBe(true)
    expect(/const \{ t \} = useI18n\(\)/.test(src!), '应实例化 t').toBe(true)
  })

  /** ★ 核心：navGroups 的 label 必须全部经 t()，不得出现硬编码中文 */
  it('navGroups 的 label 全部走 t()', () => {
    const s = src!
    const idx = s.indexOf('const navGroups = computed')
    expect(idx, 'navGroups 应为 computed（静态字符串不会跟随语言切换）').toBeGreaterThan(-1)
    const block = s.slice(idx, s.indexOf('}))', idx) + 3)
    const labels = [...block.matchAll(/label:\s*([^,\n]+)/g)].map(m => m[1].trim())
    expect(labels.length, '应解析出 nav 项').toBeGreaterThanOrEqual(10)
    for (const l of labels) {
      // MFA / VPN 是专有名词，允许字面量
      if (l === "'MFA'" || l === "'VPN'") {continue}
      expect(
        l.startsWith("t('nav."),
        `侧栏项 label 必须走 i18n，实际: ${l}\n` +
          '硬编码中文会导致切到 English 后侧栏仍是中文（实测过）。',
      ).toBe(true)
    }
  })

  it('分组标题不再硬编码，i18n 标签经 navGroupList 进入模板', () => {
    const s = src!
    // 模板里不得再出现 `>业务</span>` 这类硬编码
    for (const zh of ['业务', '运维', '开发', '安全']) {
      expect(
        s.includes(`>${zh}</span>`),
        `模板分组标题「${zh}」仍是硬编码 —— 应改为 {{ group.label }}`,
      ).toBe(false)
    }
    // 2026-11-12 侧栏重构：模板改为单循环渲染 navGroupList，
    // navGroupList 的 label 必须来自 groupLabels（i18n），否则切语言仍是中文
    expect(
      /const navGroupList = computed[\s\S]{0,400}groupLabels\.value/.test(s),
      'navGroupList 必须由 groupLabels（i18n）构建',
    ).toBe(true)
    expect(
      /\{\{\s*group\.label\s*\}\}/.test(s),
      '模板分组标题必须渲染 group.label',
    ).toBe(true)
  })

  it('所需 nav 键在两种语言里都存在', async () => {
    const LOC = import.meta.glob('../../locales/*.ts', {
      query: '?raw', import: 'default', eager: true,
    }) as Record<string, string>
    const en = Object.entries(LOC).find(([k]) => k.endsWith('en.ts'))?.[1]
    const zh = Object.entries(LOC).find(([k]) => k.endsWith('zh-CN.ts'))?.[1]
    expect(en, '读不到 en.ts').toBeTruthy()
    expect(zh, '读不到 zh-CN.ts').toBeTruthy()
    /** 从 nav: { … } 块里取键 */
    const navKeys = (text: string) => {
      const i = text.indexOf('nav: {')
      const j = text.indexOf('\n  },', i)
      return new Set([...text.slice(i, j).matchAll(/^\s*([A-Za-z_][A-Za-z0-9_]*)\s*:/gm)].map(m => m[1]))
    }
    const need = ['dashboard', 'tasks', 'messages', 'servers', 'cicd', 'logs', 'nginx',
      'database', 'devTools', 'notes', 'git', 'business', 'ops', 'devToolsGroup', 'security']
    for (const k of need) {
      expect(navKeys(en!).has(k), `en.ts 缺 nav.${k}`).toBe(true)
      expect(navKeys(zh!).has(k), `zh-CN.ts 缺 nav.${k}`).toBe(true)
    }
  })
})
