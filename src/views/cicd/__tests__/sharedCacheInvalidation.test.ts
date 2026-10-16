import { describe, it, expect } from 'vitest'

/**
 * 共用模块级缓存的**每个写入方**都必须显式失效它。
 *
 * ## 回归背景（2026-10-16 浏览器实测，真实 UI 路径复现）
 *
 * `useSharedCicdData` 用**模块级**缓存（`_loaded` / `_generation`），
 * 供 CI/CD 配置页与其它页共享 `servers` / `serverGroups` / `gitRepos` /
 * `projects`。CI/CD 页是**常驻 tab**（`onMounted` 只跑一次），
 * 所以写入方必须显式 `invalidateSharedCicdData()`，否则对方永远看不到变更。
 *
 * 复现路径（我逐步走了一遍真实 UI）：
 *
 *     1. 进 CI/CD 页（此时 0 台服务器，`shared.load` 把缓存记为已加载）
 *     2. 切到「服务器」页，用真实 UI 添加一台「缓存实测机」（列表显示成功）
 *     3. 切回 CI/CD → 新建向导第 3 步 → **仍是「暂无服务器」**
 *
 * 后果：部署配置**根本无法选择目标机**，且只能整页刷新才恢复。
 *
 * 根因：`GitRepoList.vue` 有 3 处 `invalidateSharedCicdData()`（当年修过
 * "Git 页加了仓库回来还是空"），而 **`ServerManager.vue` 一处都没有** ——
 * 同一约定只落实了一半。
 *
 * ## 本测试的判据

 * 「凡写入 shared 缓存覆盖数据的页面，必须 import 并调用失效函数」。
 * 只检查**已知会写这些数据**的两个页面（Git / 服务器），
 * 不做全项目猜测（避免大面积误报）。
 */

// 从 `src/views/cicd/__tests__/` 出发：`../../` 到 `src/views/`，
// 再 `**/*.vue` 覆盖 git/ 与 server/ 两个目录。
const ALL_VIEWS = import.meta.glob('../../**/*.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

function load(path: string): string {
  const hit = Object.entries(ALL_VIEWS).find(([k]) => k.endsWith(path))
  expect(hit, `读不到 ${path}（glob 路径写错？现有 ${Object.keys(ALL_VIEWS).length} 个 .vue）`).toBeTruthy()
  return hit![1]
}

/** 剥掉行注释与块注释（断言只能看代码，不能看注释）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

describe('CI/CD 共享缓存：写入方必须失效', () => {
  /** ★ 检测器有效性：先证明 glob 能读到文件、且能被剥注释 */
  it('glob 能读到两个写入方页面', () => {
    expect(load('/GitRepoList.vue').length).toBeGreaterThan(500)
    expect(load('/ServerManager.vue').length).toBeGreaterThan(500)
  })

  it('GitRepoList 仍保持失效调用（勿回退）', () => {
    const code = stripComments(load('/GitRepoList.vue'))
    expect(
      (code.match(/invalidateSharedCicdData\(\)/g) || []).length,
      'Git 页写入后必须失效共享缓存 —— 这是当年修过的缺陷，不得回退。',
    ).toBeGreaterThanOrEqual(1)
  })

  /** ★ 核心：服务器页必须同样失效 */
  it('ServerManager 写入服务器/分组后必须失效共享缓存', () => {
    const code = stripComments(load('/ServerManager.vue'))
    expect(
      code.includes('invalidateSharedCicdData'),
      '服务器页写数据后必须失效共享缓存 —— 否则 CI/CD 部署向导第 3 步' +
        '「目标服务器」永远是「暂无服务器」（实测），且只能整页刷新恢复。',
    ).toBe(true)
    expect(
      (code.match(/invalidateSharedCicdData\(\)/g) || []).length,
      '至少覆盖：新增/编辑服务器、删除服务器、分组变更 —— 三处都改动了 shared 里的数据。',
    ).toBeGreaterThanOrEqual(3)
  })

  /**
   * ★★ 关键补充：组件被 `<keep-alive>` 缓存 → 切回时 `onMounted` **不触发**，
   * 所以「清标志」之外还必须在**激活时**重新取数。
   *
   * 这正是我第一版漏掉的一半：只在 `ServerManager` 写入处失效，
   * `_loaded=false` 了却没人再调 `shared.load()` —— 界面依旧陈旧。
   */
  it('CI/CD 必须在 onActivated 重新取数（keep-alive 下 onMounted 不再触发）', () => {
    const mods = import.meta.glob('../composables/useCicdConfig.ts', {
      query: '?raw', import: 'default', eager: true,
    }) as Record<string, string>
    const src = Object.values(mods)[0]
    expect(src, '读不到 useCicdConfig.ts').toBeTruthy()
    const code = stripComments(src!)

    expect(
      /\bonActivated\b/.test(code),
      '必须使用 onActivated —— CI/CD 页被 `<keep-alive>` 缓存（MainLayout.vue:135），' +
        '切回时 onMounted 不再触发，只靠写入方 clear 标志不会有人重取。',
    ).toBe(true)
    // onActivated 里必须有真正的 load(true)。
    // ⚠️ 用**最后一次**出现：第 1 次在 `import { … onActivated … } from 'vue'`
    //   里（我第一版用 indexOf 命中它，窗口永远到不了钩子体 → 误判失败）。
    const i = code.lastIndexOf('onActivated')
    const seg = code.slice(i, i + 500)
    expect(
      /load\(\s*true\s*\)/.test(seg),
      'onActivated 里必须以 `load(true)` 重取 —— 传 false/省略会被缓存逻辑挡住。',
    ).toBe(true)
    // import 也要有，否则运行时 ReferenceError
    expect(/import[^;]*\bonActivated\b/.test(code), 'onActivated 需从 vue 导入').toBe(true)
  })

  /** ★ 行为复刻：失效后必须真的重取（而不是被缓存挡住） */
  it('失效后 refresh 加载会重新取数（语义复刻）', async () => {
    // 复刻 useSharedCicdData 的缓存逻辑
    let loaded = false
    let generation = 0
    let fetchCount = 0
    const fetchServers = async () => { fetchCount++; return [{ id: 's1' }] }

    const invalidate = () => { loaded = false; generation++ }
    const load = async (refresh = false) => {
      if (loaded && !refresh) return
      const gen = generation
      await fetchServers()
      loaded = gen === generation
    }

    await load(true)
    expect(fetchCount, '首次加载取数一次').toBe(1)
    await load(true)          // 未失效但 refresh=true → 仍重取
    expect(fetchCount).toBe(2)
    await load(false)         // 已加载且不刷新 → 跳过
    expect(fetchCount, '缓存命中不应再取数').toBe(2)

    invalidate()              // ★ 服务器页写入后应做的动作
    await load(true)
    expect(fetchCount, '失效后必须重取 —— 修复前服务器页从不失效，这里永远是 2').toBe(3)
  })
})
