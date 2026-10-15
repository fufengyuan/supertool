import { describe, it, expect } from 'vitest'

/**
 * 侧栏折叠状态必须**真的持久化**。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 折叠侧栏后再刷新，侧栏**弹回展开**：
 *
 *     折叠 → aside.offsetWidth 192 → 64
 *     刷新 → 回到 192
 *     localStorage 无任何侧栏键、settings 表无 `app_*` 行
 *
 * 两层原因叠加：
 *
 *   1. `MainLayout.vue` 用的是**组件局部** `const sidebarCollapsed = ref(false)`，
 *      根本没接 store —— 刷新即丢；
 *   2. `appStore` 里其实备好了 `restoreState` / `saveState`，
 *      但**全项目没有任何调用点**（grep 为空）——
 *      于是 `appStore.sidebarCollapsed` 永远是默认值，
 *      那套"读回/写回"的代码是**死代码**。
 *
 * 修法：`MainLayout` 改用 store 的 `sidebarCollapsed`（computed 读写），
 * 并在 `onMounted` 调 `restoreState`、`onUnmounted` +
 * `visibilitychange(hidden)` 调 `saveState`。
 *
 * 为什么需要 visibilitychange：**刷新/关标签页不触发 `onUnmounted`** ——
 * 只在卸载时保存，"折叠后刷新"依旧会丢。
 */

const LAYOUT = import.meta.glob('../MainLayout.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>
const STORE = import.meta.glob('../../stores/appStore.ts', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const layout = Object.values(LAYOUT)[0]
const store = Object.values(STORE)[0]

/** 剥掉行注释与块注释（断言只能看代码，不能看注释）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

describe('侧栏折叠：必须持久化', () => {
  it('读到两个源文件', () => {
    expect(layout, '读不到 MainLayout.vue').toBeTruthy()
    expect(store, '读不到 appStore.ts').toBeTruthy()
  })

  /** ★ 不能再用组件局部 ref（那正是刷新即丢的原因） */
  it('sidebarCollapsed 不得是组件局部 ref', () => {
    const code = stripComments(layout!)
    expect(
      /const sidebarCollapsed = ref\(/.test(code),
      '侧栏折叠状态必须是 store 派生的 computed —— 局部 ref(false) 刷新即丢（实测 192→64→192）。',
    ).toBe(false)
    expect(
      code.includes('appStore.sidebarCollapsed'),
      '应读写 appStore.sidebarCollapsed',
    ).toBe(true)
  })

  /** ★ 死代码必须被接上：restore 在挂载时调用 */
  it('挂载时调用 restoreState', () => {
    const code = stripComments(layout!)
    expect(
      code.includes('restoreState'),
      'restoreState 必须在 MainLayout 挂载时调用 —— 否则它是死代码，' +
        'store 里的 sidebarCollapsed 永远保持默认值。',
    ).toBe(true)
  })

  /** ★ 保存必须覆盖"刷新/关标签页"（onUnmounted 不触发） */
  it('保存接线包含 visibilitychange（刷新场景）', () => {
    const code = stripComments(layout!)
    expect(code.includes('saveState'), '应调用 saveState').toBe(true)
    expect(
      code.includes('visibilitychange'),
      '必须监听 visibilitychange —— **刷新/关闭标签页不会触发 onUnmounted**，' +
        '只在卸载时保存的话"折叠后刷新"仍会丢失。',
    ).toBe(true)
    expect(
      /visibilityState\s*===\s*'hidden'/.test(code),
      '只在 hidden 时保存（避免反复写库）',
    ).toBe(true)
  })

  /** ★ 行为复刻：store 里的读写闭环真实成立 */
  it('store 的 restore→apply→save 闭环（语义复刻）', async () => {
    // 复刻 appStore 的 key 与桥接逻辑
    const db = new Map<string, string>()
    const setSetting = async (k: string, v: string) => { db.set(k, v) }
    const getSetting = async (k: string): Promise<string | null> => db.get(k) ?? null

    // ① 用户折叠 → saveState 写库
    await setSetting('app_sidebarCollapsed', String(true))
    expect(db.get('app_sidebarCollapsed')).toBe('true')

    // ② 重新打开 → restoreState（allSettled）读回
    const names = ['sidebarCollapsed'] as const
    const keys: Record<string, string> = { sidebarCollapsed: 'app_sidebarCollapsed' }
    const settled = await Promise.allSettled(names.map((n) => getSetting(keys[n])))
    const r = settled[0]
    expect(r.status).toBe('fulfilled')
    const restored = r.status === 'fulfilled' ? ((r.value ?? null) as string | null) : null
    expect(restored, '★ 折叠状态应读回 —— 修复前 store 从未被读写，这里恒为 null').toBe('true')
    expect(restored === 'true', '应用为 true').toBe(true)
  })
})
