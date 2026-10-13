/**
 * 跨端确认对话框。
 *
 * ## 为什么需要它（2026-10-14 实测发现）
 *
 * 项目原先直接用 `@tauri-apps/plugin-dialog` 的 `confirm()`。
 * 它在**桌面端**（Tauri 运行时）由宿主弹原生框，没问题；
 * 但在 **Web 端**（浏览器访问 `stool serve`）没有 Tauri 运行时，
 * 该调用会走 IPC 并失败 —— 实测：
 *
 *     调用 plugin:dialog|message
 *     → { success: false, error: "Web 端暂未实现命令: plugin:dialog|message" }
 *
 * 而调用方普遍写成：
 *
 *     const ok = await confirm('确定删除吗？')
 *     if (ok) { doDelete() }
 *
 * `confirm` 抛出的 promise rejection **没有 catch**，于是：
 * 不弹框、无报错、`doDelete()` 永不执行 —— 表现为**点了没反应**。
 *
 * 实测确认（浏览器，`/todo` 的「清空已完成」）：
 *
 *     点击前 3 条 → 点击后仍 3 条；无可见错误、无未处理拒绝告警
 *
 * 影响 16 处调用点，且都是**破坏性操作**（删除任务/部署 nginx/删证书/
 * 删 ES 索引等）—— 即 Web 端这些操作全部静默失效。
 *
 * ## 做法
 *
 * 桌面端继续用宿主原生框（体验最好，且不改变既有行为）；
 * Web 端回退到浏览器原生 `window.confirm`。两者都是同步语义的确认，
 * 调用方代码无需改动形状。
 *
 * ⚠️ 与 CLAUDE.md「Tauri 中原生 confirm() 不弹窗」那条不冲突：
 * 那条针对的是**桌面端 webview**（WKWebView 屏蔽原生框），
 * 而这里原生框只在**非 Tauri** 环境使用 —— 该环境就是普通浏览器，
 * `window.confirm` 正常工作。
 */

import { confirm as tauriConfirm } from '@tauri-apps/plugin-dialog'
import { isTauri } from './tauri-api'

export interface ConfirmOptions {
  title?: string
  kind?: 'info' | 'warning' | 'error'
}

/**
 * 弹出确认框，返回用户是否确认。
 *
 * 任何异常都**不会抛出**：出错时返回 false（保守：宁可不让破坏性操作执行）。
 * 这一点很重要 —— 原实现漏 catch 会让整个操作静默失效，比"拒绝执行"更难排查。
 */
export async function confirmDialog(message: string, options: ConfirmOptions = {}): Promise<boolean> {
  if (!isTauri()) {
    // Web 端：浏览器原生确认框。
    // 在标题里带上 message（window.confirm 无独立 title 参数）。
    const text = options.title ? `${options.title}\n\n${message}` : message
    try {
      return window.confirm(text)
    } catch {
      return false
    }
  }
  try {
    return await tauriConfirm(message, { title: options.title, kind: options.kind })
  } catch (e) {
    // 桌面端弹框失败（极少见）：保守拒绝，并留下可诊断的日志
    console.error('[confirmDialog] 原生确认框调用失败：', e)
    return false
  }
}
