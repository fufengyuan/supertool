import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import type { VueWrapper } from '@vue/test-utils'

/**
 * 悬浮待办（FloatingTodo）＝ 桌面专属能力：Web 版必须**看不到入口**。
 *
 * ## 行为演进
 *
 * **v1（2026-10-16 上午）**：入口可见可点，点击后
 * `getTauriAPI().toggleFloatingTodo().catch(() => {})` —— **静默吞掉一切**，
 * 浏览器实测页面毫无反应（不报错、不提示、不变化）。
 * 静默失败比报错更差：用户无法判断是"点到了""在加载"还是"这功能没有"。
 *
 * **v2（同日，本次）**：入口改为 **Web 版不渲染**（`v-if="isDesktop"`），
 * 与磁盘清理页同一范式（`SettingsView.vue` 的 `v-if="isDesktop"`）。
 *
 * 为什么不满足于 v2 之前那版"可见 + 点击后 toast"：悬浮待办小球是
 * **桌面原生窗口能力**（置顶子窗口），`toggle_floating_todo` 只在 Tauri 侧
 * 实现、Web dispatch 未注册 —— 浏览器里这个功能**根本不存在**，不是"暂时
 * 不可用"。把一个永远做不到的事摆成可点击、只为了弹一句提示，仍然是在
 * 误导用户（同 CLAUDE.md「不要把完全不可用的功能摆成可用」的看板教训）。
 *
 * ## 因此本文件测两层
 *
 * 1. **渲染层（新行为，真实 mount）**：Web 不渲染卡片 / 桌面渲染卡片。
 * 2. **兜底层（静态源码）**：万一入口被重新暴露，点击仍不得静默失败。
 *
 * ## 检测器有效性（CLAUDE.md 第 18、24 条）
 *
 * "找不到元素"这类断言极易假通过（页面整体没渲染出来时它也绿）。故每条
 * 否定断言都配一条正向对照：同一次 mount 里 Web 版**其它**卡片必须存在，
 * 桌面版同一查询必须能命中悬浮待办。
 */

const mocks = vi.hoisted(() => {
  const isTauri = vi.fn()
  const toggleFloatingTodo = vi.fn()
  const push = vi.fn()
  const toastWarning = vi.fn()
  const toastError = vi.fn()
  return { isTauri, toggleFloatingTodo, push, toastWarning, toastError }
})

vi.mock('@/utils/tauri-api', () => ({
  isTauri: () => mocks.isTauri(),
  getTauriAPI: () => ({ toggleFloatingTodo: () => mocks.toggleFloatingTodo() }),
}))

vi.mock('vue-router', () => ({ useRouter: () => ({ push: mocks.push }) }))

vi.mock('@/composables/useToast', () => ({
  useToast: () => ({
    warning: mocks.toastWarning,
    error: mocks.toastError,
    success: vi.fn(),
    info: vi.fn(),
  }),
}))

import MoreToolsHub from '../MoreToolsHub.vue'

const FILES = import.meta.glob('../MoreToolsHub.vue', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

/** 剥掉行注释与块注释（静态断言只能看代码，不能看注释里的"示范文本"）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/<!--[\s\S]*?-->/g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

function mountHub(): VueWrapper {
  return mount(MoreToolsHub, { global: { stubs: { SvgIcon: true } } })
}

beforeEach(() => {
  mocks.isTauri.mockReset()
  mocks.isTauri.mockReturnValue(false)
  mocks.toggleFloatingTodo.mockClear()
  mocks.toggleFloatingTodo.mockResolvedValue(undefined)
  mocks.push.mockClear()
  mocks.toastWarning.mockClear()
  mocks.toastError.mockClear()
})

describe('悬浮待办入口：Web 版不渲染（真实 mount）', () => {
  it('读到 MoreToolsHub.vue 源码', () => {
    expect(src, '读不到 MoreToolsHub.vue（glob 路径写错？）').toBeTruthy()
  })

  it('浏览器版不渲染悬浮待办卡片与「开关」区', () => {
    const w = mountHub()
    expect(w.text()).not.toContain('悬浮待办')
    expect(w.text()).not.toContain('悬浮球')
    // 「开关」出现在页面副标题里，须按元素定位才不误伤
    expect(w.find('h2').exists(), 'Web 版不应出现「开关」区标题').toBe(false)
  })

  /** ★ 有效性：上面的否定断言不是因为"整页没渲染" */
  it('有效性：Web 版其余卡片照常渲染（否定断言不是空洞通过）', () => {
    const w = mountHub()
    const text = w.text()
    expect(text, 'Web 版仍应保留记账本/告警/周报等 Web 可用入口').toContain('记账本')
    expect(text).toContain('告警')
    expect(text).toContain('设置')
  })

  /** ★ 对照：桌面版同一查询必须命中，否则说明"找不到"出自查询本身 */
  it('桌面版渲染悬浮待办卡片（与上一条构成正反对照）', () => {
    // 先改 mock 返回值，再 mount（组件 setup 期会读取 isTauri）
    mocks.isTauri.mockReturnValue(true)
    const w = mountHub()
    expect(w.text()).toContain('悬浮待办')
    expect(w.text()).toContain('打开 / 关闭悬浮球')
    expect(w.text()).toContain('开关')
  })

  it('桌面版点击按钮调用真实命令、不弹「需桌面客户端」提示', async () => {
    mocks.isTauri.mockReturnValue(true)
    const w = mountHub()
    const btn = w
      .findAll('button')
      .find((b) => b.text().includes('打开 / 关闭悬浮球'))
    expect(btn, '桌面端应存在悬浮球按钮').toBeTruthy()
    await btn!.trigger('click')
    await flushPromises()
    expect(mocks.toggleFloatingTodo).toHaveBeenCalledTimes(1)
  })

  it('桌面版命令失败时把真实错误提示出来（不静默）', async () => {
    mocks.isTauri.mockReturnValue(true)
    mocks.toggleFloatingTodo.mockRejectedValueOnce(new Error('window already closed'))
    const w = mountHub()
    const btn = w.findAll('button').find((b) => b.text().includes('打开 / 关闭悬浮球'))
    await btn!.trigger('click')
    await flushPromises()
    expect(mocks.toastError, '命令失败必须报错，不得回到"毫无反应"').toHaveBeenCalled()
    expect(String(mocks.toastError.mock.calls[0]?.[0])).toContain('window already closed')
  })

  /**
   * ★ 兜底路径（v2 之后仍要成立）：入口因故在 Web 可见时，
   * 点击必须说话，不得静默 —— 这是 v1 那次"毫无反应"的原始症状。
   */
  it('运行时判定为非桌面：点击只提示、绝不调用命令、绝不静默', async () => {
    mocks.isTauri.mockReturnValue(true) // 先渲染出入口
    const w = mountHub()
    const btn = w.findAll('button').find((b) => b.text().includes('打开 / 关闭悬浮球'))
    expect(btn).toBeTruthy()
    mocks.isTauri.mockReturnValue(false) // 运行时环境并非桌面
    await btn!.trigger('click')
    await flushPromises()
    expect(mocks.toggleFloatingTodo, '非桌面端不得真的去调桌面命令').not.toHaveBeenCalled()
    expect(mocks.toastWarning, '必须给出明确提示').toHaveBeenCalled()
    expect(String(mocks.toastWarning.mock.calls[0]?.[0])).toMatch(/桌面客户端|浏览器版/)
  })
})

describe('悬浮待办兜底：入口若被重新暴露，仍不得静默失败（静态源码）', () => {
  /** 隐藏方式必须是条件渲染，而不是 CSS 隐藏（DOM 里留着=可被审查/脚本触发） */
  it('开关区用 v-if="isDesktop" 隐藏', () => {
    const code = stripComments(src!)
    expect(
      /v-if="isDesktop"/.test(code),
      'Web 版必须以 v-if="isDesktop" 条件渲染隐藏入口，而非 CSS 隐藏。',
    ).toBe(true)
    expect(
      /const isDesktop\s*=\s*isTauri\(\)/.test(code),
      'isDesktop 应来自既有的 isTauri() 判定。',
    ).toBe(true)
  })

  /** ★ 不得再静默吞错 */
  it('toggleFloatingTodo 不得使用空 catch 吞掉错误', () => {
    const code = stripComments(src!)
    const i = code.indexOf('toggleFloatingTodo')
    expect(i, '未找到 toggleFloatingTodo').toBeGreaterThan(-1)
    const seg = code.slice(i, i + 700)
    expect(
      /catch\(\(\)\s*=>\s*\{\s*\}\)/.test(seg),
      '不得用 `.catch(() => {})` 吞掉错误 —— 那正是"点击后毫无反应"的原因。',
    ).toBe(false)
  })

  /** 兜底提示：入口将来被重新暴露时，Web 版仍要说话而不是静默 */
  it('非桌面分支保留明确 toast（入口隐藏之外的兜底）', () => {
    const code = stripComments(src!)
    const i = code.indexOf('async function toggleFloatingTodo')
    expect(i, 'toggleFloatingTodo 应是 async 函数').toBeGreaterThan(-1)
    const seg = code.slice(i, i + 700)
    expect(/isTauri\(\)/.test(seg), '入口处应判断 isTauri()').toBe(true)
    expect(
      /toast\.(warning|error|info)\s*\(/.test(seg),
      '必须有 toast 提示 —— 静默失败让用户无从判断功能是否存在。',
    ).toBe(true)
    expect(
      /桌面客户端|浏览器版/.test(seg),
      '提示文案要指明"需要桌面客户端/当前是浏览器版"。\n实际：' + seg.slice(0, 220),
    ).toBe(true)
  })

  /** 反向：桌面端仍要真正调用命令 */
  it('桌面端仍调用真实命令', () => {
    const code = stripComments(src!)
    const i = code.indexOf('async function toggleFloatingTodo')
    const seg = code.slice(i, i + 700)
    expect(
      /toggleFloatingTodo\(\)/.test(seg.replace(/^[\s\S]*?isTauri/, '')),
      '桌面端分支仍须调用 getTauriAPI().toggleFloatingTodo()',
    ).toBe(true)
  })

  /** 检测器有效性：确认剥注释后的文本确实含预期片段 */
  it('检测器有效性：能读到函数体（防永远绿）', () => {
    const code = stripComments(src!)
    const i = code.indexOf('async function toggleFloatingTodo')
    expect(i).toBeGreaterThan(-1)
    expect(code.slice(i, i + 700).length).toBeGreaterThan(120)
  })
})
