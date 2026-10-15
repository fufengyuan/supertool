/**
 * 账号管理 API（桌面端 IPC）回归测试。
 *
 * **架构背景（本次修复的最终形态）**：账号管理是桌面端独占功能，桌面端 App 通过
 * Tauri IPC 直连 core（`account_*` 命令），**不需要 JWT、不需要本机 Web 服务在跑**。
 *
 * 历史缺陷：曾误用 HTTP（`/api/admin/*`），而桌面端 `supertool_token` 是空的
 * （桌面端免登录，只自动持有 IM token），导致请求不带 `Authorization`
 * → 后端 `auth_middleware` 返回 401「未登录」→ 账号列表加载失败。
 * 现改为 IPC 后，这条 token 依赖被**结构性消除**：前端不再传任何 token，
 * Web 端 `/api/invoke` dispatch 也不注册 `account_*` 命令（结构性不可达）。
 *
 * 本测试锁死前端与 core 的**返回体契约**（core 返回 `{success, data:{users}}`）：
 * - 成功：解析 `res.data.users`
 * - 失败：透出后端中文 error 文案
 * - 命令名与参数形状不得漂移
 */
import { describe, it, expect, beforeAll, beforeEach, afterEach, vi } from 'vitest'

/** core/src/commands_account.rs 的真实返回体形状 */
const USERS = [
  { id: 'id-admin', username: 'admin', role: 'admin', created_at: '2026-09-14T01:44:20Z' },
  { id: 'id-desktop', username: 'desktop', role: 'user', created_at: '2026-09-14T06:10:05Z' },
]

/**
 * 显式超时：每条用例都要 `loadAdminApi()`（`vi.resetModules()` + 动态
 * `import('../tauri-api')`），而 tauri-api 是超大模块（约 3600 行）。
 * 首次加载实测 >1.4s；并行跑满 36 个测试文件、机器负载高时**破 vitest
 * 默认 5s** → 随机变红（`Test timed out in 5000ms`，报错位置飘忽）。
 *
 * 这是本仓库第二例同类脆弱（前一个 `sessionProbeRole.test.ts`）。
 * 修法沿用同一套：`beforeAll` 预热动态 import + 每条用例显式超时。
 */
const IPC_TEST_TIMEOUT = 20_000

type Call = { cmd: string; args: Record<string, unknown> }
let calls: Call[] = []
/** 命令 → 返回体（模拟 Tauri IPC 的 invoke 返回值） */
let handlers: Record<string, (args: Record<string, unknown>) => unknown> = {}

beforeAll(async () => {
  // 预热：先让 tauri-api 的模块图完成 transform/加载，
  // 把首次加载代价挪出「单条用例」的超时窗口。
  // （用例内仍会 `vi.resetModules()` 重新加载 —— 契约需要干净模块。）
  await import('../tauri-api')
}, IPC_TEST_TIMEOUT)

beforeEach(async () => {
  calls = []
  handlers = {}
  localStorage.clear()
  // 模拟桌面端 Tauri 环境：invoke 是 IPC 入口
  ;(window as any).__TAURI_INTERNALS__ = {
    transformCallback: () => 0,
    invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
      calls.push({ cmd, args })
      const h = handlers[cmd]
      if (!h) return null
      return h(args)
    },
  }
  vi.resetModules()
})

afterEach(() => {
  delete (window as any).__TAURI_INTERNALS__
  vi.resetModules()
})

async function loadAdminApi() {
  const mod = await import('../tauri-api')
  return mod.adminApi
}

describe('adminApi（桌面端 IPC）', () => {
  it('listUsers：调用 account_list_users 并解析 data.users', async () => {
    handlers['account_list_users'] = () => ({ success: true, data: { users: USERS } })
    const adminApi = await loadAdminApi()

    const res = await adminApi.listUsers()

    expect(calls.map(c => c.cmd)).toContain('account_list_users')
    expect(res.users).toHaveLength(2)
    expect(res.users[0].username).toBe('admin')
  }, IPC_TEST_TIMEOUT)

  it('listUsers：失败时透出后端 error 文案', async () => {
    handlers['account_list_users'] = () => ({ success: false, error: '数据库不可用' })
    const adminApi = await loadAdminApi()

    await expect(adminApi.listUsers()).rejects.toThrow('数据库不可用')
  }, IPC_TEST_TIMEOUT)

  it('createUser：传 username/password/role，role 缺省为 null', async () => {
    handlers['account_create_user'] = () => ({
      success: true,
      data: { user: { id: 'n1', username: 'zhangsan', role: 'user', created_at: '' } },
    })
    const adminApi = await loadAdminApi()

    await adminApi.createUser('zhangsan', 'secret123')
    const call = calls.find(c => c.cmd === 'account_create_user')!
    expect(call.args).toMatchObject({ username: 'zhangsan', password: 'secret123', role: null })
  }, IPC_TEST_TIMEOUT)

  it('createUser：指定角色时原样透传', async () => {
    handlers['account_create_user'] = () => ({
      success: true,
      data: { user: { id: 'n2', username: 'boss', role: 'admin', created_at: '' } },
    })
    const adminApi = await loadAdminApi()

    await adminApi.createUser('boss', 'secret123', 'admin')
    const call = calls.find(c => c.cmd === 'account_create_user')!
    expect(call.args.role).toBe('admin')
  }, IPC_TEST_TIMEOUT)

  it('updateUser：改密/改角色缺省为 null（后端按 null 判定「不改」）', async () => {
    handlers['account_update_user'] = () => ({
      success: true,
      data: { user: { id: 'u1', username: 'userb', role: 'admin', created_at: '' } },
    })
    const adminApi = await loadAdminApi()

    await adminApi.updateUser('u1', { role: 'admin' })
    const call = calls.find(c => c.cmd === 'account_update_user')!
    expect(call.args).toMatchObject({ id: 'u1', password: null, role: 'admin' })
  }, IPC_TEST_TIMEOUT)

  it('deleteUser：传 id，失败时透出 error（如「不能删内置 desktop」）', async () => {
    handlers['account_delete_user'] = () => ({
      success: false,
      error: '内置 desktop 账号供桌面端 IM 使用，不能删除',
    })
    const adminApi = await loadAdminApi()

    await expect(adminApi.deleteUser('id-desktop')).rejects.toThrow('不能删除')
    expect(calls.find(c => c.cmd === 'account_delete_user')!.args).toMatchObject({
      id: 'id-desktop',
    })
  }, IPC_TEST_TIMEOUT)

  it('全程不依赖任何 token（IPC 结构性免 JWT）', async () => {
    handlers['account_list_users'] = () => ({ success: true, data: { users: USERS } })
    // 刻意不写任何 token
    expect(localStorage.getItem('supertool_token')).toBeNull()
    expect(localStorage.getItem('supertool_im_token')).toBeNull()
    const adminApi = await loadAdminApi()

    const res = await adminApi.listUsers()
    expect(res.users).toHaveLength(2)
  }, IPC_TEST_TIMEOUT)
})