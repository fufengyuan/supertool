/**
 * `userRole` 的行为契约测试。
 *
 * ## 为什么需要
 *
 * 本模块是「Web 端角色感知入口」的**唯一状态源**：
 * `router/index.ts` 的会话探测写入它，`DBManager.vue` 读它决定是否拦下写 SQL。
 * 此前它**一个测试都没有** —— 而它一旦出错，两种失败方向都很糟：
 *
 * - 误判为非管理员 → 管理员的写操作被前端拦下（功能回归）
 * - 误判为管理员 → 只是入口不弱化，**安全仍由后端保证**
 *
 * 所以本模块的取值原则是「**宁可放行入口，不可误伤用户**」，
 * 与后端 `requires_admin` 的「宁可拦错」方向相反 —— 这是**有意的分层**：
 * 前端只负责体验，后端才是边界。
 */

import { describe, it, expect, beforeEach } from 'vitest'
import { setCurrentRole, getCurrentRole, isAdminUser, ADMIN_ONLY_HINT } from '../userRole'

describe('userRole', () => {
  // 模块状态是全局单例，每条用例前重置，避免相互污染
  beforeEach(() => setCurrentRole(undefined))

  it('初始为 unknown（探测完成前不应误伤）', () => {
    expect(getCurrentRole()).toBe('unknown')
    expect(isAdminUser()).toBe(true)
  })

  it('role=admin → 管理员', () => {
    setCurrentRole('admin')
    expect(getCurrentRole()).toBe('admin')
    expect(isAdminUser()).toBe(true)
  })

  it('role=user → 非管理员（这是唯一会弱化入口的取值）', () => {
    setCurrentRole('user')
    expect(getCurrentRole()).toBe('user')
    expect(isAdminUser()).toBe(false)
  })

  /**
   * ⚠️ 关键契约：`unknown` 必须按**管理员**处理。
   *
   * 三个理由（见实现处注释）：
   * ① 桌面 Tauri 端没有 Web 角色体系，若 unknown 返回 false，
   *    **整个桌面应用的入口会全部变灰**；
   * ② 探测是异步的，返回 false 会让首屏"闪一下禁用"；
   * ③ 安全性不依赖此处 —— 后端 `requires_admin` 始终会拦。
   *
   * 若有人出于"fail-closed 更安全"把它改成 false，会直接破坏桌面端。
   * 故此处显式钉住，并要求改动者看到这条说明。
   */
  it('未知角色一律按管理员放行（防"fail-closed"式误改破坏桌面端）', () => {
    for (const v of [undefined, null, '', 'ghost', 'ADMIN', 'User', 'root'] as const) {
      setCurrentRole(v as string | undefined | null)
      expect(getCurrentRole()).toBe('unknown')
      expect(isAdminUser()).toBe(true)
    }
  })

  it('大小写敏感：只有精确的 "user" 才算非管理员', () => {
    // 后端返回的是小写字面量（webserver/src/auth.rs 的 match 分支），
    // 这里刻意不做大小写归一：出现 'User' 说明上游契约已变，
    // 宁可退化为 unknown（放行）也不要凭猜测判定制裁用户。
    setCurrentRole('User')
    expect(isAdminUser()).toBe(true)
    setCurrentRole('user')
    expect(isAdminUser()).toBe(false)
  })

  it('提示文案稳定（多处 UI 共用）', () => {
    expect(ADMIN_ONLY_HINT).toBe('仅管理员可用')
  })
})
