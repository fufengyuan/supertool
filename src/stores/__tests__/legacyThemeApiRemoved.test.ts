import { describe, it, expect } from 'vitest'

/**
 * 旧的 `dark`/`light` 主题子系统**必须保持不存在**。
 *
 * ## 背景（2026-10-16 死代码扫描）
 *
 * `appStore` 里原有一组旧主题代码（`initTheme` / `toggleTheme` /
 * `isDark` / `setDark`）：读 `getSetting('theme')` 的 `'dark' | 'light'`，
 * 并写 `document.documentElement.setAttribute('data-theme', 'dark'|'light')`。
 *
 * 它们已被 `utils/theme.ts` 的 `useTheme()` + `settingsStore`
 * （存 `settings.json`，取值 **`cupcake` / `sunset`**）完全取代，
 * 且**全项目没有任何调用点**。
 *
 * ## 为什么"留着比删掉危险"
 *
 * 当前主题体系里**没有 `dark` 这个主题名**（是 `sunset`）。
 * 任何人将来误调一次 `appStore.toggleTheme()`，就会把 `data-theme`
 * 设成一个**不存在的值** → 主题**静默失效**（回落到默认样式，不报错、
 * 不告警），而调用方还以为切换成功了。
 *
 * 死代码最常见的危害不是"占地方"，而是**看起来可用**。
 *
 * ## 本测试是反向断言
 *
 * 锁住"这组名字不得重新出现在 appStore 的导出面"，
 * 并自带**检测器有效性检查**（CLAUDE.md 第 24 条）：
 * 先确认能读到确实存在的导出项，否则本测试会永远绿。
 */

const FILES = import.meta.glob('../../stores/appStore.ts', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

/** 取 store 的 return { … } 导出面 */
function exports(): string {
  const s = src!
  const i = s.lastIndexOf('return {')
  expect(i, '未找到 store 的 return 导出块').toBeGreaterThan(-1)
  return s.slice(i)
}

/** 剥掉行注释与块注释（断言只能看代码，不能看注释）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

describe('appStore：旧主题子系统必须保持不存在', () => {
  it('读到 appStore.ts', () => {
    expect(src, '读不到 appStore.ts（glob 路径写错？）').toBeTruthy()
  })

  /** ★ 检测器有效性：必须先证明能读到"确实存在"的导出项 */
  it('导出面可读且包含已知存在项（防止测试永远绿）', () => {
    const e = stripComments(exports())
    expect(e.length, '导出面为空 —— 解析失效').toBeGreaterThan(20)
    for (const must of ['restoreState', 'saveState', 'sidebarCollapsed']) {
      expect(e.includes(must), `导出面应包含 ${must}（读不到说明解析失效，本测试即失去意义）`).toBe(true)
    }
  })

  /** ★ 反向：旧主题的四个名字不得回到导出面 */
  it('旧主题 API 不得重新出现在导出面', () => {
    const e = stripComments(exports())
    for (const gone of ['initTheme', 'toggleTheme', 'setDark', 'isDark']) {
      expect(
        new RegExp(`\\b${gone}\\b\\s*,`).test(e),
        `${gone} 不得出现在 appStore 导出面 —— 旧主题已被 useTheme+settingsStore 取代，` +
          '而 setDark 写的 data-theme=dark 在当前主题体系里根本不存在（会静默失效）。',
      ).toBe(false)
    }
  })

  /** ★ 反向：不得再有任何地方读写 'dark'/'light' 这两个旧主题名 */
  it('appStore 不得再操作旧主题名 dark/light', () => {
    const code = stripComments(src!)
    expect(
      /getSetting\(\s*['"]theme['"]\s*\)/.test(code),
      '不得再读 `getSetting("theme")` —— 主题现在存 settings.json（cupcake/sunset）。',
    ).toBe(false)
    expect(
      /setSetting\(\s*['"]theme['"]/.test(code),
      '不得再写 `setSetting("theme", …)` —— 同上。',
    ).toBe(false)
    expect(
      /data-theme['"],\s*['"](dark|light)['"]/.test(code) ||
      /setAttribute\(\s*'data-theme'\s*,\s*'dark'/.test(code),
      '不得再把 data-theme 设成 dark/light —— 当前主题名是 cupcake/sunset，' +
        '设成不存在的值会让主题静默回落。',
    ).toBe(false)
  })
})
