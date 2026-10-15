import { describe, it, expect } from 'vitest'

/**
 * **全局外壳**组件（每个页面都会渲染到）的文案必须走 i18n。
 *
 * ## 回归背景（2026-10-15）
 *
 * 排查 i18n 覆盖率时发现：`en.ts` 的 `common` 命名空间**早就有**
 * `close` / `cancel` / `confirm` 等键，但 `Modal.vue`（所有弹窗的底座）
 * 把关闭按钮写死了中文：
 *
 *     <button @click="close">关闭</button>
 *
 * 于是切到 English 后，**每一个弹窗**的关闭按钮仍是「关闭」。
 * 同类还有 `FeatureIntroModal.vue`（首次进入各模块都会弹）与
 * `PageFind.vue`（Ctrl+F 页面内查找）。
 *
 * 判据（与 `docs/i18n-coverage.md` 一致）：**键已存在却硬编码 = 缺陷**；
 * 域完全没有命名空间 = 未覆盖，不算缺陷。这三个组件属前者。
 */

const FILES = import.meta.glob('../**/*.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

function find(name: string): string {
  const hit = Object.entries(FILES).find(([k]) => k.endsWith(`/${name}`))
  expect(hit, `未扫到 ${name}`).toBeTruthy()
  return hit![1]
}

describe('全局外壳组件 i18n', () => {
  it('扫描本身有效（能读到组件源码）', () => {
    expect(Object.keys(FILES).length).toBeGreaterThan(20)
  })

  it('Modal 的关闭按钮走 i18n', () => {
    const s = find('ui/Modal.vue')
    expect(s.includes("from 'vue-i18n'"), 'Modal 应引入 i18n').toBe(true)
    expect(
      s.includes('>关闭</button>'),
      'Modal 的关闭按钮不得硬编码中文 —— 它是所有弹窗的底座，' +
        '写死会让切 English 后每个弹窗都还是中文。',
    ).toBe(false)
    expect(s.includes("t('common.close')"), '应使用 common.close').toBe(true)
  })

  it('FeatureIntroModal 的跳过/知道了走 i18n', () => {
    const s = find('FeatureIntroModal.vue')
    expect(s.includes("from 'vue-i18n'"), '应引入 i18n').toBe(true)
    for (const hard of ['>跳过</button>', '>知道了，开始使用</button>']) {
      expect(s.includes(hard), `不得硬编码「${hard}」`).toBe(false)
    }
    expect(s.includes("t('common.skip')"), '应使用 common.skip').toBe(true)
    expect(s.includes("t('common.gotIt')"), '应使用 common.gotIt').toBe(true)
  })

  it('PageFind 的 placeholder 走 i18n', () => {
    const s = find('PageFind.vue')
    expect(s.includes("from 'vue-i18n'"), '应引入 i18n').toBe(true)
    expect(s.includes('placeholder="页面内查找..."'), 'placeholder 不得硬编码').toBe(false)
    expect(s.includes("t('common.pageFind')"), '应使用 common.pageFind').toBe(true)
  })

  it('用到的键在两种语言里都存在（否则会显示原始 key）', () => {
    const LOC = import.meta.glob('../../locales/*.ts', {
      query: '?raw', import: 'default', eager: true,
    }) as Record<string, string>
    const en = Object.entries(LOC).find(([k]) => k.endsWith('en.ts'))?.[1]
    const zh = Object.entries(LOC).find(([k]) => k.endsWith('zh-CN.ts'))?.[1]
    expect(en, '读不到 en.ts').toBeTruthy()
    expect(zh, '读不到 zh-CN.ts').toBeTruthy()
    const keysOf = (text: string, ns: string) => {
      const i = text.indexOf(`  ${ns}: {`)
      const j = text.indexOf('\n  },', i)
      return new Set(
        [...text.slice(i, j).matchAll(/^\s{4}([A-Za-z_][A-Za-z0-9_]*)\s*:/gm)].map((m) => m[1]),
      )
    }
    for (const k of ['close', 'skip', 'gotIt', 'pageFind']) {
      expect(keysOf(en!, 'common').has(k), `en.ts 缺 common.${k}`).toBe(true)
      expect(keysOf(zh!, 'common').has(k), `zh-CN.ts 缺 common.${k}`).toBe(true)
    }
  })
})
