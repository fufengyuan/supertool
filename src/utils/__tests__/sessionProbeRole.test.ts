/**
 * 会话探测（`router/index.ts::hasSessionCookie`）的契约测试。
 *
 * ## 为什么单独测这一段
 *
 * 该探测同时承担两件事：
 *   ① 判定登录态（返回 boolean，决定路由放行/跳登录）
 *   ② **顺带**取回用户角色喂给 `userRole`（不额外发请求）
 *
 * 第 ② 件是"捎带"的，绝不能把第 ① 件拖下水 —— 即
 * **角色解析失败时，登录判定必须照常成立**。
 * 否则一旦 `/api/auth/me` 的响应结构变化，全站会被误判为未登录。
 *
 * 这条契约在实现里是靠「`setCurrentRole` 包在独立 try/catch 内」保证的，
 * 很容易被后人"顺手简化"掉（比如把 json 解析提到外层 try），
 * 故用测试钉住。
 */

import { describe, it, expect, vi, beforeAll, beforeEach, afterEach } from 'vitest'
import { resetSessionProbe } from '../../router/index'
import { getCurrentRole, setCurrentRole } from '../userRole'

/**
 * 触发一次探测：路由守卫在导航到受保护页时才会调用 hasSessionCookie。
 *
 * ⚠️ 必须先离开再回来：`router.push('/todo')` 在**已经位于** /todo 时是 no-op，
 * 守卫根本不会执行 —— 我第一版就踩了这个坑，导致「未登录应跳登录页」两条
 * 用例误判为通过/失败（fetch 压根没被调用）。
 */
/**
 * 路由驱动的测试要等**真实 Vue Router** 完成 `push()`，而
 * `import('../../router/index')` 只在**首次**调用时初始化整棵路由树：
 * 实测单条用例可达 ~2.8s，逼近 vitest 默认 5s 上限 ——
 * 并行跑满 34 个文件、机器负载高时会**随机超时变红**
 * （本地复现约 1/3 概率，报错固定为 `Test timed out in 5000ms`）。
 *
 * 双保险：① `beforeAll` 里**预热**这次动态 import（把模块初始化代价
 * 挪出不计入单条用例超时的位置）；② 给每条用例显式超时。
 * 只加超时不预热的话，慢的根因还在，负载更高时仍会破新的上限。
 */
const ROUTER_TEST_TIMEOUT = 20_000

beforeAll(async () => {
  // ★ 只做**模块加载预热**，不要 `await router.isReady()` ——
  //   本测试没有 `createApp().use(router)`，路由永远不会进入 ready 态，
  //   `isReady()` 的 Promise 挂到超时（我第一版就这么写，
  //   报 `Hook timed out in 20000ms`，5 条用例全被 skip）。
  await import('../../router/index')
}, ROUTER_TEST_TIMEOUT)

async function probeOnce() {
  const router = (await import('../../router/index')).default
  // 先跳到一个不会触发探测的放行页（/login 与 /pair 都在守卫里直接 next()）
  await router.push('/login')
  await new Promise(r => setTimeout(r, 0))
  await router.push('/todo')
  await new Promise(r => setTimeout(r, 0))
  return router.currentRoute.value.path
}

describe('会话探测顺带取角色', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    setCurrentRole(undefined)
    resetSessionProbe()
  })
  afterEach(() => {
    vi.unstubAllGlobals()
    resetSessionProbe()
    setCurrentRole(undefined)
  })

  it('正常响应：登录成立且角色被记录', async () => {
    fetchMock.mockResolvedValue({
      ok: true,
      json: async () => ({ success: true, data: { id: '1', username: 'bob', role: 'user' } }),
    })
    await probeOnce()
    expect(getCurrentRole()).toBe('user')
  }, ROUTER_TEST_TIMEOUT)

  /**
   * ★ 核心断言：响应体不是合法 JSON 时，
   *   登录判定仍为真（不被误踢回登录页），角色退化为 unknown。
   */
  it('角色解析失败 → 登录判定不受影响', async () => {
    fetchMock.mockResolvedValue({
      ok: true,
      json: async () => {
        throw new Error('body not json')
      },
    })
    const path = await probeOnce()
    // 仍停在受保护页，说明守卫认为"已登录"
    expect(path).toBe('/todo')
    // 角色保持 unknown → isAdminUser() 放行入口（不误伤）
    expect(getCurrentRole()).toBe('unknown')
  }, ROUTER_TEST_TIMEOUT)

  it('响应缺少 data.role → 不抛错，角色为 unknown', async () => {
    fetchMock.mockResolvedValue({
      ok: true,
      json: async () => ({ success: true }),
    })
    const path = await probeOnce()
    expect(path).toBe('/todo')
    expect(getCurrentRole()).toBe('unknown')
  }, ROUTER_TEST_TIMEOUT)

  it('401 未登录 → 不放行（探测的本职）', async () => {
    fetchMock.mockResolvedValue({ ok: false, status: 401, json: async () => ({}) })
    const path = await probeOnce()
    expect(path).not.toBe('/todo')
  }, ROUTER_TEST_TIMEOUT)

  it('fetch 本身抛错 → 视为未登录，且不污染角色', async () => {
    fetchMock.mockRejectedValue(new Error('network down'))
    const path = await probeOnce()
    expect(path).not.toBe('/todo')
    expect(getCurrentRole()).toBe('unknown')
  }, ROUTER_TEST_TIMEOUT)
})
