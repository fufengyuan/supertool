/**
 * `useNginxConfig.loadServers` 的隔离性契约测试。
 *
 * ## 回归背景（2026-10-14 浏览器实测发现）
 *
 * 原实现把两个**相互独立**的请求放在同一个 try 块里：
 *
 *     try {
 *       servers.value = await getTauriAPI().getAllServers() || []
 *       serverGroups.value = await getTauriAPI().getServerGroups() || []   // ← 抛错
 *     } catch (err) { handleError(...) }
 *
 * `get_server_groups` 在 Web 端未实现 → 第二行抛错 → **整个函数中断**。
 * 关键在于 `getAllServers()` **已经成功赋值**，但调用方仍会收到异常，
 * 表现为「Nginx → 新增预设」弹窗里显示**「去添加服务器」**，
 * 而库里明明有服务器（实测：库中 1 台 / UI 显示 0 台）→ 无法创建预设。
 *
 * 修复：两个请求各自独立 try/catch；分组拿不到就降级为「无分组」。
 *
 * ## 本测试锁什么
 *
 * ① **分组失败不得影响服务器列表**（核心契约）
 * ② 分组失败时降级为空数组，而不是让异常逃逸
 * ③ 服务器请求自身失败时仍走 handleError（错误不被吞掉）
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'

const getAllServers = vi.fn()
const getServerGroups = vi.fn()
const handleError = vi.fn()

vi.mock('@/utils/tauri-api', () => ({
  getTauriAPI: () => ({
    getAllServers: (...a: unknown[]) => getAllServers(...a),
    getServerGroups: (...a: unknown[]) => getServerGroups(...a),
  }),
  isTauri: () => false,
}))

// 其余依赖按最小可用的方式打桩，避免把整张大网拖进来
vi.mock('@/composables/useToast', () => ({
  useToast: () => ({ success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn() }),
}))
// ⚠️ 实际用的是 composable（`useErrorHandler()` 返回 `{ handleError }`），
// 不是直接 import 的函数 —— 我第一次按 `@/utils/errorHandler` 打桩，
// 结果 mock 根本没接上（测试失败但原因与契约无关）。
vi.mock('../useErrorHandler', () => ({
  useErrorHandler: () => ({ handleError: (...a: unknown[]) => handleError(...a) }),
}))

import { useNginxConfig } from '../useNginxConfig'

describe('useNginxConfig.loadServers 的隔离性', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('分组请求失败时，服务器列表**仍然填充**（核心契约）', async () => {
    getAllServers.mockResolvedValue([{ id: 's1', name: 'nginx-host', host: '127.0.0.1', port: 22 }])
    getServerGroups.mockRejectedValue(new Error('Web 端暂未实现命令: get_server_groups'))

    const { servers, serverGroups, loadServers } = useNginxConfig()
    // 修复前这里会抛错（异常逃逸到调用方）
    await expect(loadServers()).resolves.toBeUndefined()

    expect(servers.value).toHaveLength(1)
    expect(servers.value[0].name).toBe('nginx-host')
    // 分组降级为空，而不是 undefined / 残留旧值
    expect(serverGroups.value).toEqual([])
  })

  it('分组失败**不应**把错误抛给调用方，也不该走 handleError', async () => {
    getAllServers.mockResolvedValue([])
    getServerGroups.mockRejectedValue(new Error('not implemented'))

    const { loadServers } = useNginxConfig()
    await loadServers()

    // 分组是可选辅助能力，报错只会打扰用户 → 静默降级
    expect(handleError).not.toHaveBeenCalled()
  })

  it('服务器请求自身失败时，错误**不被吞掉**', async () => {
    getAllServers.mockRejectedValue(new Error('db locked'))
    getServerGroups.mockResolvedValue([])

    const { loadServers } = useNginxConfig()
    await loadServers()

    expect(handleError).toHaveBeenCalled()
  })

  it('两个请求都成功时各自赋值', async () => {
    getAllServers.mockResolvedValue([{ id: 's1', name: 'a', host: 'h', port: 22 }])
    getServerGroups.mockResolvedValue([{ id: 'g1', name: '生产' }])

    const { servers, serverGroups, loadServers } = useNginxConfig()
    await loadServers()

    expect(servers.value).toHaveLength(1)
    expect(serverGroups.value).toHaveLength(1)
  })
})
