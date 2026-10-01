/**
 * 图片处理器的文件预览 URL 适配层。
 *
 * 背景：原实现直接调用 Tauri 的 `convertFileSrc()`，它在 Web 端（浏览器直连
 * 14200 端口）没有 `window.__TAURI_INTERNALS__`，会直接抛异常 → 预览失败。
 *
 * 策略：
 *  - 桌面端：走 Tauri asset 协议（需 tauri.conf.json 配好 security.assetProtocol.scope）
 *  - Web 端：调用后端 `lan_read_image_file`（三端均已实现）拿 base64 → data URL，
 *           浏览器可直接 <img src> 渲染
 */

import { isTauri } from '@/utils/tauri-api'

/** 桌面端：Tauri asset URL；非 Tauri 环境返回空串（交由 data URL 兜底） */
export function fileToAssetUrl(path: string): string {
  if (!path) {return ''}
  if (!isTauri()) {return ''}
  const conv = (window as any).__TAURI_INTERNALS__?.convertFileSrc
  return typeof conv === 'function' ? conv(path) : ''
}

/** data URL 缓存：同路径不重复拉取；处理结果路径每次都是新 uuid，天然不冲突 */
const dataUrlCache = new Map<string, string>()
/** 缓存上限，避免长会话累积（超出后整体清空，实现简单且足够） */
const CACHE_LIMIT = 40

/** Web 端（及 asset 不可用时）：把服务端本地图片读成 data URL */
export async function fileToDataUrl(path: string): Promise<string> {
  if (!path) {return ''}
  const cached = dataUrlCache.get(path)
  if (cached) {return cached}
  try {
    // 走统一的 invoke 通道：桌面端直接调用，Web 端由 tauri-api 内部转成 HTTP /api/invoke。
    // lan_read_image_file 三端均已注册（core / tauri / webserver dispatch），
    // 返回 { success, data: { base64, mime } }
    const { invoke } = await import('@tauri-apps/api/core')
    if (typeof (window as any).__TAURI_INTERNALS__ === 'undefined') {
      // 非 Tauri：交给 tauri-api 的 Web HTTP 通道
      const { getTauriAPI } = await import('@/utils/tauri-api')
      const res: any = await (getTauriAPI() as any).lanReadImageFile?.(path)
      return extractDataUrl(res, path)
    }
    const res: any = await invoke('lan_read_image_file', { filePath: path })
    return extractDataUrl(res, path)
  } catch {
    return ''
  }
}

/** 从各种可能的返回结构中抽出 data URL 并缓存 */
function extractDataUrl(res: any, path: string): string {
  const b64 = res?.data?.base64 || res?.base64 || ''
  const mime = res?.data?.mime || res?.mime || 'image/png'
  if (!b64) {return ''}
  const url = `data:${mime};base64,${b64}`
  if (dataUrlCache.size >= CACHE_LIMIT) {dataUrlCache.clear()}
  dataUrlCache.set(path, url)
  return url
}

/**
 * 统一入口：返回可直接用于 <img src> 的 URL。
 * 桌面端同步返回 asset URL；Web 端异步取 data URL。
 */
export async function resolveImageUrl(path: string): Promise<string> {
  const asset = fileToAssetUrl(path)
  if (asset) {return asset}
  return fileToDataUrl(path)
}
