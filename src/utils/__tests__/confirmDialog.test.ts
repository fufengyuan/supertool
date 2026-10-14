/**
 * `confirmDialog` / `openDialog` / `saveDialog` / `openExternal` 的**双分支**测试。
 *
 * ## 为什么必须测桌面分支
 *
 * 本仓库的渲染测试全部跑在 jsdom 下，`isTauri()` 恒为 false → **只走 Web 分支**。
 * 而 2026-10 的跨端迁移把 **22 处**调用点从 `plugin-dialog` 切到了本模块，
 * 桌面分支（`tauriConfirm`）在此前**从未被执行过** —— 即「改的是桌面端行为，
 * 却只验证了 Web 端」。这条测试把两个分支都钉住。
 *
 * ## 关键断言点
 *
 * 1. 桌面端走插件、Web 端**不**触插件（否则 Web 会抛「暂未实现」）
 * 2. 任何异常都返回 false（保守拒绝）—— 破坏性操作宁可不执行
 * 3. Web 端把 title 拼进 message（`window.confirm` 无独立 title 参数）
 * 4. `openDialog` / `saveDialog` 在 Web 端返回 null 而**不抛错**
 * 5. `openExternal` Web 端用 `window.open`、桌面端用 plugin-opener
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'

const tauriConfirm = vi.fn()
const tauriOpen = vi.fn()
const tauriSave = vi.fn()
const tauriOpenUrl = vi.fn()

vi.mock('@tauri-apps/plugin-dialog', () => ({
  confirm: (...a: unknown[]) => tauriConfirm(...a),
  open: (...a: unknown[]) => tauriOpen(...a),
  save: (...a: unknown[]) => tauriSave(...a),
}))
vi.mock('@tauri-apps/plugin-opener', () => ({
  openUrl: (...a: unknown[]) => tauriOpenUrl(...a),
}))

import { confirmDialog, openDialog, saveDialog, openExternal } from '../confirmDialog'

/** 模拟桌面端运行时（isTauri() 的判据） */
function setTauri(on: boolean) {
  const w = window as unknown as Record<string, unknown>
  if (on) w.__TAURI_INTERNALS__ = {}
  else delete w.__TAURI_INTERNALS__
}

describe('confirmDialog 跨端行为', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    setTauri(false)
  })
  afterEach(() => setTauri(false))

  it('桌面端：走插件原生框，返回其值', async () => {
    setTauri(true)
    tauriConfirm.mockResolvedValue(true)
    await expect(confirmDialog('确定删除？', { title: '确认', kind: 'warning' })).resolves.toBe(true)
    expect(tauriConfirm).toHaveBeenCalledWith('确定删除？', { title: '确认', kind: 'warning' })
  })

  it('桌面端：用户点取消 → false，且不抛错', async () => {
    setTauri(true)
    tauriConfirm.mockResolvedValue(false)
    await expect(confirmDialog('确定？')).resolves.toBe(false)
  })

  it('桌面端：插件抛错 → 保守返回 false（不把异常抛给调用方）', async () => {
    setTauri(true)
    tauriConfirm.mockRejectedValue(new Error('IPC down'))
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {})
    await expect(confirmDialog('确定？')).resolves.toBe(false)
    expect(spy).toHaveBeenCalled() // 留有可诊断日志
    spy.mockRestore()
  })

  // ⚠️ 本仓库的 jsdom 环境**没有** window.confirm（`typeof window.confirm` 为
  // 'undefined'，实测确认），因此不能用 `vi.spyOn(window, 'confirm')`。
  // 直接赋值定义它 —— 这同时说明：若真机上 confirm 缺失，
  // `confirmDialog` 的 try/catch 会安全返回 false（下方第 3 条正是锁这个）。
  it('Web 端：用 window.confirm，且**不触碰**插件', async () => {
    setTauri(false)
    const w = window as unknown as Record<string, unknown>
    const orig = w.confirm
    const calls: unknown[] = []
    w.confirm = (m: unknown) => { calls.push(m); return true }
    await expect(confirmDialog('确定删除？')).resolves.toBe(true)
    expect(calls).toEqual(['确定删除？'])
    expect(tauriConfirm).not.toHaveBeenCalled()
    w.confirm = orig
  })

  it('Web 端：title 被拼进 message（window.confirm 无独立 title 参数）', async () => {
    setTauri(false)
    const w = window as unknown as Record<string, unknown>
    const orig = w.confirm
    const calls: unknown[] = []
    w.confirm = (m: unknown) => { calls.push(m); return false }
    await confirmDialog('正文', { title: '标题' })
    expect(calls).toEqual(['标题\n\n正文'])
    w.confirm = orig
  })

  it('Web 端：window.confirm 抛错 → false', async () => {
    setTauri(false)
    const w = window as unknown as Record<string, unknown>
    const orig = w.confirm
    w.confirm = () => { throw new Error('blocked') }
    await expect(confirmDialog('确定？')).resolves.toBe(false)
    w.confirm = orig
  })

  it('Web 端：window.confirm 缺失（非浏览器宿主）→ false 而非崩溃', async () => {
    setTauri(false)
    const w = window as unknown as Record<string, unknown>
    const orig = w.confirm
    delete w.confirm
    await expect(confirmDialog('确定？')).resolves.toBe(false)
    w.confirm = orig
  })
})

describe('openDialog / saveDialog 的降级语义', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    setTauri(false)
  })
  afterEach(() => setTauri(false))

  it('Web 端：openDialog 返回 null 而非抛错（调用方按取消处理）', async () => {
    setTauri(false)
    await expect(openDialog({ directory: true })).resolves.toBeNull()
    expect(tauriOpen).not.toHaveBeenCalled()
  })

  it('Web 端：saveDialog 返回 null 而非抛错', async () => {
    setTauri(false)
    await expect(saveDialog({ title: '保存' })).resolves.toBeNull()
    expect(tauriSave).not.toHaveBeenCalled()
  })

  it('桌面端：openDialog 透传插件结果', async () => {
    setTauri(true)
    tauriOpen.mockResolvedValue('/tmp/picked')
    await expect(openDialog({ multiple: false })).resolves.toBe('/tmp/picked')
  })

  it('桌面端：插件抛错 → null（不抛给调用方）', async () => {
    setTauri(true)
    tauriOpen.mockRejectedValue(new Error('boom'))
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {})
    await expect(openDialog()).resolves.toBeNull()
    spy.mockRestore()
  })
})

describe('openExternal 跨端行为', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    setTauri(false)
  })
  afterEach(() => setTauri(false))

  it('Web 端：走 window.open，不触碰 plugin-opener', async () => {
    setTauri(false)
    const spy = vi.spyOn(window, 'open').mockReturnValue({} as Window)
    await expect(openExternal('https://example.com')).resolves.toBe(true)
    expect(spy).toHaveBeenCalledWith('https://example.com', '_blank', 'noopener,noreferrer')
    expect(tauriOpenUrl).not.toHaveBeenCalled()
    spy.mockRestore()
  })

  it('桌面端：走 plugin-opener', async () => {
    setTauri(true)
    tauriOpenUrl.mockResolvedValue(undefined)
    await expect(openExternal('https://example.com')).resolves.toBe(true)
    expect(tauriOpenUrl).toHaveBeenCalledWith('https://example.com')
  })

  it('桌面端：插件抛错 → false（不抛给调用方）', async () => {
    setTauri(true)
    tauriOpenUrl.mockRejectedValue(new Error('no browser'))
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {})
    await expect(openExternal('https://example.com')).resolves.toBe(false)
    spy.mockRestore()
  })
})
