/**
 * API base 地址（独立模块）。
 *
 * 单独抽出来是为了**打破循环依赖**：`tauri-api.ts` 需要 `msg-crypto.ts`
 * （加密调用），而 `msg-crypto.ts` 又要知道 API base。二者共用本模块即可。
 */

/** Web 模式下的 API base（默认同源；构建时可由 VITE_API_BASE 覆盖）。 */
export const API_BASE = import.meta.env.VITE_API_BASE || ''
