/**
 * 当前登录用户的角色（Web 端）。
 *
 * ## 为什么需要它
 *
 * 后端 `requires_admin` 会拦住非管理员的高危命令（如 `db_execute_write`），
 * 但前端此前**完全没有角色概念**，于是出现落差：
 *
 *   非管理员在数据库管理器点「执行」写语句
 *   → 按钮可见可点 → 收到「无权执行该操作（仅管理员）」
 *
 * 报错本身是对的（安全修复的预期结果），但「按钮可见却必然失败」是体验缺陷。
 * 本模块让入口可以**提前禁用并说明原因**，而不是让用户撞墙。
 *
 * ## 数据来源
 *
 * `/api/auth/me` 的响应里已带 `role`（webserver/src/auth.rs），
 * 由 `src/router/index.ts` 的会话探测**顺带填充**——该探测本来就要发这个请求，
 * 因此这里**不增加任何网络开销**。
 *
 * ## 刻意保持最小
 *
 * 只记录角色、只暴露一个判断函数。不做「按命令名维护一张 admin 清单」——
 * 那份清单的权威定义在后端 `security.rs::requires_admin`，前端复制一份
 * 就是「同一事实两处定义」，必然漂移（本仓库反复踩到的缺陷模式）。
 * 前端只用于**弱化入口**；真正的拦截始终由后端负责。
 */

export type UserRole = 'admin' | 'user' | 'unknown'

let currentRole: UserRole = 'unknown'

/** 由会话探测调用（见 src/router/index.ts）。 */
export function setCurrentRole(role: string | undefined | null) {
  currentRole = role === 'admin' ? 'admin' : role === 'user' ? 'user' : 'unknown'
}

export function getCurrentRole(): UserRole {
  return currentRole
}

/**
 * 当前用户是否为管理员。
 *
 * `unknown`（尚未探测到，或桌面 Tauri 模式）返回 **true**：
 * ① Tauri 桌面端本就没有 Web 的角色体系，返回 false 会让所有入口变灰；
 * ② 探测是异步的，返回 false 会在首屏造成"短暂禁用"的闪烁；
 * ③ 安全性不依赖此处——后端始终会拦，这里只影响入口是否弱化。
 */
export function isAdminUser(): boolean {
  return currentRole !== 'user'
}

/** 供 UI 显示「仅管理员可用」提示时的统一文案。 */
export const ADMIN_ONLY_HINT = '仅管理员可用'
