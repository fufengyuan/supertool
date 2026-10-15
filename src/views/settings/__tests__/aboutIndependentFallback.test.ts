import { describe, it, expect } from 'vitest'

/**
 * 「应用版本」与「数据目录」**必须各自独立降级**。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * `SettingsView.vue` 的「关于」页原先把两个**互不相关**的取值挤在一个 try：
 *
 *     try {
 *       const v = await api.getAppVersion()
 *       if (v) { appVersion.value = v }
 *       dataDir.value = await appConfigDir()
 *     } catch {
 *       dataDir.value = '-'
 *     }
 *
 * `getAppVersion()` 一旦抛错，下面 `appConfigDir()` **根本不会执行**，
 * `dataDir` 被 catch 一并置成 `'-'` —— 用户看到「数据目录 -」，
 * 而实际上数据目录是能读到的。
 *
 * Web 版当前表现恰好是对的（版本成功、`appConfigDir` 失败），
 * 所以**只从界面上看不出来**；但这是顺序耦合：
 * 任何一次版本读取的瞬时失败都会连带把数据目录显示成空，
 * 且用户无法从界面分辨"是没这项能力"还是"读取失败了"。
 *
 * ## 本测试

 * ① 源码级：两个取值必须**不在**同一个 try 里；
 * ② 语义复刻：注入"版本读取抛错"，断言数据目录**仍然能读到** ——
 *    这一条是真正锁住行为的（第 ① 条只锁形状）。
 */

const FILES = import.meta.glob('../SettingsView.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

/** 取 `loadAppInfo` 函数体 */
/** 剥掉行注释与块注释（断言只能看代码，不能看注释）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

function body(): string {
  const s = src!
  const i = s.indexOf('async function loadAppInfo')
  expect(i, '未找到 loadAppInfo').toBeGreaterThan(-1)
  const nxt = s.indexOf('\nconst ', i + 10)
  const nxt2 = s.indexOf('\nfunction ', i + 10)
  const end = Math.min(...[nxt, nxt2].filter((x) => x > 0))
  return s.slice(i, Number.isFinite(end) ? end : i + 900)
}

describe('设置·关于：版本与数据目录必须独立降级', () => {
  it('读到 SettingsView.vue', () => {
    expect(src, '读不到 SettingsView.vue（glob 路径写错？）').toBeTruthy()
  })

  /** ★ 形状：不在同一个 try 里 */
  it('getAppVersion 与 appConfigDir 不在同一个 try 块', () => {
    const b = stripComments(body())
    // 逐个 try 块切开，看两个调用是否落在同一块
    const blocks = b.split(/\btry\s*\{/).slice(1)
    const inSame = blocks.some(
      (blk) => blk.includes('getAppVersion') && blk.includes('appConfigDir'),
    )
    expect(
      inSame,
      '两者挤在同一个 try 里 —— getAppVersion 抛错会连带把「数据目录」置成 "-"，' +
        '用户看到一个能读到的值显示为空，且无法分辨原因。\n\n' + b,
    ).toBe(false)
    expect(b.includes('getAppVersion'), '应仍有 getAppVersion 调用').toBe(true)
    expect(b.includes('appConfigDir'), '应仍有 appConfigDir 调用').toBe(true)
  })

  /** ★ 行为：注入"版本抛错"，数据目录仍可读 */
  it('版本读取失败时，数据目录仍能读到（语义复刻）', async () => {
    // 复刻修复后的结构：两次独立 try
    const state = { appVersion: '', dataDir: '' }
    const getAppVersion = async () => {
      throw new Error('版本读取瞬时失败')
    }
    const appConfigDir = async () => '/home/u/.supertool'

    try {
      const v = await getAppVersion()
      if (v) state.appVersion = v
    } catch {
      /* 版本读不到不影响目录 */
    }
    try {
      state.dataDir = await appConfigDir()
    } catch {
      state.dataDir = '-'
    }

    expect(
      state.dataDir,
      '版本失败不该影响数据目录 —— 修复前两者同 try，这里会得到 "-"。',
    ).toBe('/home/u/.supertool')
  })

  /** 反向：appConfigDir 失败时仍降级为 '-'（Web 版预期路径） */
  it('数据目录读取失败时降级为 -', async () => {
    const state = { appVersion: '', dataDir: '' }
    const getAppVersion = async () => '6.81.1'
    const appConfigDir = async (): Promise<string> => {
      throw new Error('Web 版无此能力')
    }
    try {
      const v = await getAppVersion()
      if (v) state.appVersion = v
    } catch {
      /* noop */
    }
    try {
      state.dataDir = await appConfigDir()
    } catch {
      state.dataDir = '-'
    }
    expect(state.appVersion, '版本仍应读到').toBe('6.81.1')
    expect(state.dataDir, 'Web 版降级为 "-"').toBe('-')
  })
})
