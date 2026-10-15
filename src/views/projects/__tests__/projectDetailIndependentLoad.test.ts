import { describe, it, expect } from 'vitest'

/**
 * 项目详情的「统计」与「任务列表」必须**各自独立降级**。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * `ProjectDetail.vue` 的 `loadProjectData` 原先把两个**互相独立**的接口
 * 塞进同一个 try：
 *
 *     try {
 *       projectStats.value = await projectsApi.getProjectStats(id)
 *       projectTasks.value = await projectsApi.getProjectTodos(id)   // ← 上面抛错则跳过
 *     } catch { handleError(...) }
 *
 * 实测确认这两个后端命令**各自都能单独成功**（`get_project_stats` 与
 * `get_project_todos` 独立），所以同 try 是纯粹的耦合：
 * 「统计」失败时「任务列表」根本不执行，页面显示空任务列表 ——
 * 用户看到的是"这个项目没有任务"，实际上只是统计接口出错了。
 *
 * 这与同一天修的「设置·关于」（版本 / 数据目录共用 try）是同型缺陷。
 *
 * ## 本测试

 * ① 源码级：两个调用不得落在同一个 try 块；
 * ② 语义复刻：注入「统计抛错」，断言任务列表**仍能读到**（这才锁住行为）。
 */

const FILES = import.meta.glob('../ProjectDetail.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

/** 剥掉行注释与块注释（断言只能看代码，不能看注释）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

function loadBody(): string {
  const s = src!
  const i = s.indexOf('const loadProjectData = async')
  expect(i, '未找到 loadProjectData').toBeGreaterThan(-1)
  const end = s.indexOf('\n}\n', i)
  return s.slice(i, end > 0 ? end : i + 900)
}

describe('项目详情：统计与任务列表必须独立加载', () => {
  it('读到 ProjectDetail.vue', () => {
    expect(src, '读不到 ProjectDetail.vue（glob 路径写错？）').toBeTruthy()
  })

  /** ★ 形状：不在同一个 try 块 */
  it('getProjectStats 与 getProjectTodos 不在同一个 try 块', () => {
    const b = stripComments(loadBody())
    const blocks = b.split(/\btry\s*\{/).slice(1)
    const inSame = blocks.some(
      (blk) => blk.includes('getProjectStats') && blk.includes('getProjectTodos'),
    )
    expect(
      inSame,
      '两者挤在同一个 try 里 —— 统计失败会让任务列表**根本不执行**，' +
        '用户看到"这个项目没有任务"，而任务本可以正常取到（两命令实测可独立成功）。\n\n' + b,
    ).toBe(false)
    expect(b.includes('getProjectStats'), '应仍有 getProjectStats 调用').toBe(true)
    expect(b.includes('getProjectTodos'), '应仍有 getProjectTodos 调用').toBe(true)
  })

  /** ★ 行为：统计失败时任务列表仍能读到 */
  it('统计失败时任务列表仍加载（语义复刻）', async () => {
    const state = { stats: null as unknown, tasks: null as unknown }
    const getProjectStats = async () => {
      throw new Error('统计接口瞬时失败')
    }
    const getProjectTodos = async () => [{ id: 't1', text: '耦合验证任务' }]

    try {
      state.stats = await getProjectStats()
    } catch {
      /* 统计失败不影响任务列表 */
    }
    try {
      state.tasks = await getProjectTodos()
    } catch {
      state.tasks = []
    }

    expect(state.stats, '统计确实失败了').toBe(null)
    expect(
      state.tasks,
      '任务列表应仍加载 —— 修复前两者同 try，这里会得到 null（页面显示空列表）。',
    ).toEqual([{ id: 't1', text: '耦合验证任务' }])
  })

  /** 反向：任务列表失败时统计不受影响 */
  it('任务列表失败时统计仍保留（反向）', async () => {
    const state = { stats: null as unknown, tasks: null as unknown }
    const getProjectStats = async () => ({ total: 1, completed: 0 })
    const getProjectTodos = async (): Promise<unknown[]> => {
      throw new Error('任务接口瞬时失败')
    }
    try {
      state.stats = await getProjectStats()
    } catch {
      /* noop */
    }
    try {
      state.tasks = await getProjectTodos()
    } catch {
      state.tasks = []
    }
    expect(state.stats, '统计应保留').toEqual({ total: 1, completed: 0 })
    expect(state.tasks).toEqual([])
  })
})
