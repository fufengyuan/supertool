import { describe, it, expect } from 'vitest'

/**
 * 桌面专属入口在 Web 版必须**给出提示**，不得静默失败。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 「更多功能 → 悬浮待办 · 打开 / 关闭悬浮球」在浏览器版点击后
 * **页面毫无反应**：不报错、不提示、不变化。用户无法判断是
 * "点到了"、"在加载"、还是"这个功能没有"。
 *
 * 根因：

 * ```text
 * function toggleFloatingTodo() {
 *   getTauriAPI().toggleFloatingTodo().catch(() => {})   // ← 吞掉一切
 * }
 * ```
 *
 * 而 `toggle_floating_todo` 是**桌面专属**（Web dispatch 未注册）。
 * 静默失败是比报错更差的形式 —— 报错至少告诉用户"不行"。
 *
 * ## 修法（沿用项目既有范式）

 * `isTauri()` 判断 + 明确 toast；并把真实错误暴露出来，
 * 而不是 `.catch(() => {})`。
 */

const FILES = import.meta.glob('../MoreToolsHub.vue', {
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

describe('悬浮球开关：Web 版必须给出提示', () => {
  it('读到 MoreToolsHub.vue', () => {
    expect(src, '读不到 MoreToolsHub.vue（glob 路径写错？）').toBeTruthy()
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

  /** ★ 必须有 isTauri 判断 + 明确提示 */
  it('非桌面环境给出明确说明而不是静默返回', () => {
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
