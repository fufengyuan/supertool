import { describe, it, expect } from 'vitest'

/**
 * 默认主题必须是「科技风（supertool）」，且三套主题都能选（2026-11-12）。
 *
 * 注意：`styles.css` 的主题声明**不在这里断言** —— 该文件经 Vite 的 CSS 管线处理，
 * `import.meta.glob('?raw')` 会返回空字符串（实测），改为由 `scripts/theme_guard.py`
 * 直接读文件文本校验（与 page_transition_guard.py 同一套路）。
 *
 * 背景：原默认主题是 daisyUI `cupcake`（浅色 + 薄荷绿），用户明确否定
 * 「绿油油的，不像运维系统」，要求科技酷炫风。这里锁住三件事，防止回退：
 *   1. 自定义主题 `supertool` 为默认（由 scripts/theme_guard.py 校验 styles.css）；
 *   2. 旧默认 cupcake 不再是默认（否则新装用户仍是薄荷绿）；
 *   3. 设置里三套主题都可选，老用户主题迁移只迁移「仍是旧默认 cupcake」的人。
 */

function pick(mods: Record<string, string>, label: string): string {
  const src = Object.values(mods)[0]
  if (!src) {throw new Error(`读不到源码：${label}（glob 路径写错？）`)}
  return src
}

const SETTINGS = pick(
  import.meta.glob('../settings.ts', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'settings.ts'
)
const THEME = pick(
  import.meta.glob('../theme.ts', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'theme.ts'
)
const LAYOUT = pick(
  import.meta.glob('../../layouts/MainLayout.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'MainLayout.vue'
)
const SETTINGS_VIEW = pick(
  import.meta.glob('../../views/settings/SettingsView.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'SettingsView.vue'
)

describe('主题默认值与迁移（settings.ts）', () => {
  it('默认主题是 supertool', () => {
    expect(SETTINGS).toMatch(/theme:\s*"supertool"/)
    // 主题清单（新增主题时同步本数组；跨文件一致性由 scripts/theme_guard.py 兜底）
    expect(SETTINGS, 'ThemeName 需声明全部风格').toMatch(/type ThemeName\s*=/)
    for (const name of ['supertool', 'cyber', 'obsidian', 'ocean', 'aurora', 'daylight', 'sand', 'mist', 'cupcake', 'sunset']) {
      expect(SETTINGS, `ThemeName 缺少 ${name}`).toContain(`"${name}"`)
    }
  })

  it('老用户迁移只改旧默认 cupcake，显式选过 sunset 的保留', () => {
    expect(SETTINGS).toContain('migrateThemeIfNeeded')
    expect(SETTINGS, 'cupcake → supertool').toMatch(/this\.theme === "cupcake" \? "supertool" : this\.theme/)
    expect(SETTINGS, '迁移版本号用于只迁移一次').toMatch(/THEME_VERSION\s*=\s*2/)
  })
})

describe('主题切换与深色判定', () => {
  it('切换顺序包含全部主题，且科技风在首位', () => {
    const m = THEME.match(/THEME_ORDER:\s*ThemeName\[\]\s*=\s*\[([\s\S]*?)\]/)
    expect(m, '找不到 THEME_ORDER').toBeTruthy()
    const listed = [...m![1].matchAll(/"([^"]+)"/g)].map(x => x[1])
    expect(listed[0], '默认主题科技风应在首位').toBe('supertool')
    for (const name of ['supertool', 'cyber', 'obsidian', 'ocean', 'aurora', 'daylight', 'sand', 'mist', 'cupcake', 'sunset']) {
      expect(listed, `THEME_ORDER 缺少 ${name}`).toContain(name)
    }
  })

  it('深色判定集中在 isDarkTheme（浅色主题 = aurora / cupcake）', () => {
    expect(SETTINGS, '应提供 isDarkTheme 与 LIGHT_THEMES').toContain('isDarkTheme')
    expect(SETTINGS).toMatch(/LIGHT_THEMES[^=]*=\s*\["aurora",\s*"daylight",\s*"sand",\s*"mist",\s*"cupcake"\]/)
    expect(LAYOUT, 'MainLayout 应调用 isDarkTheme，而不是硬编码某个主题名').toContain(
      'const isDark = computed(() => isDarkTheme(settingsStore.theme))'
    )
  })

  it('明暗语义通过 data-theme-kind 暴露（scoped 样式不枚举主题名）', () => {
    expect(THEME, 'theme.ts 应写入 data-theme-kind').toContain('data-theme-kind')
    expect(THEME, '应基于 isDarkTheme 判定明暗').toContain('isDarkTheme')
  })

  it('设置页提供全部 10 套主题（可视化选择器）', () => {
    for (const name of ['supertool', 'cyber', 'obsidian', 'ocean', 'aurora', 'daylight', 'sand', 'mist', 'cupcake', 'sunset']) {
      expect(SETTINGS_VIEW, `设置页应提供 ${name} 选项`).toContain(`value: '${name}'`)
    }
    expect(SETTINGS_VIEW, '应使用 setTheme 而不是二态 toggle').toContain('setTheme(')
  })
})
