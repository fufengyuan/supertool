// @vitest-environment happy-dom
/**
 * IM/远程管理面的「内置服务端口解析」回归测试。
 *
 * 背景（2026-11-26 审查 P0）：桌面端 `getImHttpBase()` / `remoteBase()` 在端口
 * 尚未探测时**回退到硬编码的 14200**，且 `imInvoke` / `imConnect` 从不主动触发
 * 探测。后果：
 *   ① 14200 被别的程序或另一个 SuperTool 实例占用时，IM 会连到错误的服务器；
 *   ② 冷启动时内置 Web 还在异步 bind，首屏请求直接失败（只 console.error）。
 * 表现为「同事机器 IM 对话框空白 / 时好时坏」。
 *
 * 这里锁住的行为：`imInvoke` 在 Tauri 环境下**必须先探测**端口，探测失败要
 * 返回明确的错误信息，而不是静默拿 14200 去发请求。
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'

// 模拟 Tauri 环境
const tauriFlag = { value: true }
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async () => ({ success: true, data: null })),
}))
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => () => {}),
}))

describe('IM 内置服务端口解析', () => {
  let fetchMock: ReturnType<typeof vi.fn>

  beforeEach(() => {
    vi.resetModules()
    tauriFlag.value = true
    // happy-dom 下注入 __TAURI_INTERNALS__ 让 isTauri() 返回 true
    ;(window as any).__TAURI_INTERNALS__ = { invoke: () => {} }
    fetchMock = vi.fn()
    vi.stubGlobal('fetch', fetchMock)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    delete (window as any).__TAURI_INTERNALS__
    vi.restoreAllMocks()
  })

  it('探测全部候选端口失败时抛错，而不是静默返回空会话列表', async () => {
    // 所有 /api/health 都失败
    fetchMock.mockRejectedValue(new Error('ECONNREFUSED'))

    const mod = await import('../tauri-api')
    const api = mod.getTauriAPI() as any

    // 关键断言：必须抛错。原实现 `return []` 会让界面显示「没有会话」，
    // 用户完全看不出是连接失败还是真没有数据。
    await expect(api.imGetConversations()).rejects.toThrow(/内置服务|14200|不可用|无法连接/)
  })

  it('读取会话列表失败时错误信息可读（非空）', async () => {
    fetchMock.mockImplementation(async (url: string) => {
      if (String(url).includes('/api/health')) return { ok: true }
      return { ok: true, json: async () => ({ success: false, error: '数据库繁忙' }) }
    })
    // 让登录成功，这样后续 im_get_conversations 才会真正发出
    fetchMock.mockImplementation(async (url: string) => {
      const u = String(url)
      if (u.includes('/api/health')) return { ok: true }
      if (u.includes('/api/auth/login')) {
        return { ok: true, json: async () => ({ success: true, data: { token: 'x' } }) }
      }
      return { ok: true, json: async () => ({ success: false, error: '数据库繁忙' }) }
    })

    const mod = await import('../tauri-api')
    const api = mod.getTauriAPI() as any
    await expect(api.imGetConversations()).rejects.toThrow('数据库繁忙')
  })

  it('探测到可用端口后使用探测结果，而不是硬编码 14200', async () => {
    // 14200 失败，14999 成功 → 后续请求应打向 14999
    const calls: string[] = []
    fetchMock.mockImplementation(async (url: string) => {
      calls.push(String(url))
      if (String(url).includes('14999')) {
        return { ok: true, json: async () => ({ success: true, data: { token: 't' } }) }
      }
      throw new Error('ECONNREFUSED')
    })

    const mod = await import('../tauri-api')
    const api = mod.getTauriAPI() as any
    await api.imGetConversations().catch(() => {})

    // 必须探测过 14999（说明遍历了候选列表，而不是直接用第一个）
    expect(calls.some((u) => u.includes('14999'))).toBe(true)
  })
})
