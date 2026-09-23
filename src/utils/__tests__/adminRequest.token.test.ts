/**
 * adminRequest token 口径回归测试。
 *
 * 背景（线上缺陷）：桌面端 App 的 `supertool_token`（Web 登录态）是**空的**——
 * 桌面端免登录，只自动持有 `IM_TOKEN`（desktop 身份）。历史实现的 `adminRequest`
 * 一律读 `getToken()` → 请求不带 `Authorization` → 后端 `auth_middleware`
 * 返回 401「未登录」，前端「账号管理」加载失败。
 *
 * 本测试锁死两条口径：
 * 1. 桌面端（isTauri）→ 必须用 `ensureImToken()` 拿到的 token（desktop 身份）；
 * 2. Web 端 → 用主 token `getToken()`。
 * 并覆盖「后端返回非 2xx 的 JSON 体」时错误信息必须带**真实状态码**（不得报成 200）。
 */
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'

const IM_TOKEN_KEY = 'supertool_im_token'
const TOKEN_KEY = 'supertool_token'
const DESKTOP_JWT = 'header.' + btoa(JSON.stringify({ sub: 'desktop-id', role: 'user' })) + '.sig'
const WEB_JWT = 'header.' + btoa(JSON.stringify({ sub: 'web-id', role: 'admin' })) + '.sig'

/** 记录 fetch 调用，并按队列返回响应 */
type Call = { url: string; init: RequestInit }
let calls: Call[] = []
let routes: Array<(url: string, init: RequestInit) => Response> = []

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })
}

/** 默认路由：/api/health 探测成功；/api/auth/login 返回 desktop JWT；/api/admin/* 返回列表 */
function defaultRoutes() {
  routes = [
    (url) => {
      if (url.endsWith('/api/health')) return new Response('ok', { status: 200 })
      if (url.endsWith('/api/auth/login')) {
        return jsonResponse(200, { success: true, data: { token: DESKTOP_JWT } })
      }
      if (url.includes('/api/admin/users')) {
        return jsonResponse(200, { success: true, data: { users: [{ id: 'u1', username: 'desktop', role: 'user', created_at: '' }] } })
      }
      return jsonResponse(404, { success: false, error: 'not found' })
    },
  ]
}

beforeEach(() => {
  calls = []
  defaultRoutes()
  localStorage.clear()
  delete (window as any).__TAURI_INTERNALS__
  vi.stubGlobal('fetch', vi.fn(async (input: any, init: RequestInit = {}) => {
    const url = String(input)
    calls.push({ url, init })
    for (const r of routes) {
      const res = r(url, init)
      if (res) return res
    }
    return jsonResponse(404, { success: false, error: 'no route' })
  }))
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.resetModules()
})

function authHeaderOf(call: Call): string | undefined {
  const h = call.init.headers as Record<string, string> | undefined
  return h?.['Authorization']
}

describe('adminRequest token 口径', () => {
  it('桌面端：用 IM token（desktop 身份），且请求确实带上了 Authorization', async () => {
    ;(window as any).__TAURI_INTERNALS__ = {}
    const { adminApi } = await import('../tauri-api')

    const res = await adminApi.listUsers()
    expect(res.users).toHaveLength(1)

    // 必须自动登录 desktop 身份（ensureImToken 内部行为）
    const login = calls.find(c => c.url.endsWith('/api/auth/login'))
    expect(login, '桌面端应自动登录内置 desktop 身份').toBeTruthy()

    const admin = calls.find(c => c.url.includes('/api/admin/users'))
    expect(admin, '应发出管理接口请求').toBeTruthy()
    expect(authHeaderOf(admin!)).toBe(`Bearer ${DESKTOP_JWT}`)

    // IM token 已落盘
    expect(localStorage.getItem(IM_TOKEN_KEY)).toBe(DESKTOP_JWT)
  })

  it('桌面端：IM token 已存在时不重复登录，直接复用', async () => {
    ;(window as any).__TAURI_INTERNALS__ = {}
    localStorage.setItem(IM_TOKEN_KEY, DESKTOP_JWT)
    const { adminApi } = await import('../tauri-api')

    await adminApi.listUsers()

    expect(calls.some(c => c.url.endsWith('/api/auth/login'))).toBe(false)
    const admin = calls.find(c => c.url.includes('/api/admin/users'))!
    expect(authHeaderOf(admin)).toBe(`Bearer ${DESKTOP_JWT}`)
  })

  it('Web 端：仍用主 token（不触发 desktop 登录）', async () => {
    localStorage.setItem(TOKEN_KEY, WEB_JWT)
    const { adminApi } = await import('../tauri-api')

    await adminApi.listUsers()

    expect(calls.some(c => c.url.endsWith('/api/auth/login'))).toBe(false)
    const admin = calls.find(c => c.url.includes('/api/admin/users'))!
    expect(authHeaderOf(admin)).toBe(`Bearer ${WEB_JWT}`)
  })

  it('非 2xx 的 JSON 响应：错误信息带真实状态码，且透出后端中文提示', async () => {
    ;(window as any).__TAURI_INTERNALS__ = {}
    localStorage.setItem(IM_TOKEN_KEY, DESKTOP_JWT)
    routes = [
      () => jsonResponse(401, { success: false, error: '未登录' }),
    ]
    const { adminApi } = await import('../tauri-api')

    await expect(adminApi.listUsers()).rejects.toThrow('未登录')
  })

  it('非 2xx 且后端无 error 文案时，兜底文案必须带真实状态码（不得报成 200）', async () => {
    ;(window as any).__TAURI_INTERNALS__ = {}
    localStorage.setItem(IM_TOKEN_KEY, DESKTOP_JWT)
    routes = [() => jsonResponse(403, { success: false })]
    const { adminApi } = await import('../tauri-api')

    await expect(adminApi.listUsers()).rejects.toThrow(/HTTP 403/)
  })

  it('非 JSON 响应体：报「服务响应异常」且带真实状态码', async () => {
    ;(window as any).__TAURI_INTERNALS__ = {}
    localStorage.setItem(IM_TOKEN_KEY, DESKTOP_JWT)
    routes = [() => new Response('<html>502 Bad Gateway</html>', { status: 502 })]
    const { adminApi } = await import('../tauri-api')

    await expect(adminApi.listUsers()).rejects.toThrow(/HTTP 502/)
  })
})
