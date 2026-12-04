/**
 * Tauri 插件调用必须跨端安全（源码级回归测试）。
 *
 * ## 背景（2026-10-14 实测发现）
 *
 * `@tauri-apps/plugin-dialog` / `plugin-opener` 等插件在 **Web 端**
 * （浏览器访问 `stool serve`）没有宿主运行时，调用会走 IPC 并失败：
 *
 *     POST /api/invoke { cmd: 'plugin:dialog|message' }
 *     → { success: false, error: "Web 端暂未实现命令: plugin:dialog|message" }
 *
 * 而项目里这些调用**普遍没有 catch**：
 *
 *     const ok = await confirm('确定删除吗？')
 *     if (ok) { doDelete() }
 *
 * → 不弹框、无报错、`doDelete()` 永不执行，表现为**点了没反应**。
 *
 * 实测确认（浏览器 /todo「清空已完成」）：点击前后都是 3 条，无任何提示。
 * 共 16 处 confirm + 若干 open/save/openUrl，全是**破坏性或有副作用的操作**
 * （删任务 / 部署 nginx / 删证书 / 删 ES 索引 / 上传目录…）。
 *
 * ## 本测试锁什么
 *
 * 禁止在业务代码里直接 `await confirm(` / `await open(` / `await openUrl(`，
 * 必须走 `@/utils/confirmDialog` 的跨端封装（桌面端用宿主原生框、
 * Web 端回退到浏览器原生能力或如实返回 null）。
 *
 * 与 `ipcChannel.test.ts` 同一思路：**源码扫描**而非渲染测试 ——
 * 渲染测试默认 `isTauri()` 为 false 走 Web 分支，恰好掩盖这类问题。
 */

import { describe, it, expect } from 'vitest'

const MODULES = import.meta.glob('../../**/*.{ts,vue}', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>

/** 允许直接调用插件对话框的文件（每项必须写明理由） */
const ALLOWED = new Set([
  // 跨端封装自身
  'src/utils/confirmDialog.ts',
  // 本测试（文档字符串含示例）
  'src/utils/__tests__/pluginDialog.test.ts',
  // IPC 通道实现：`showOpenDialogForDirs` 等就是通道的对外 API，
  // 它本身必须调用插件；调用方拿到的是通道返回的错误对象而非未捕获异常。
  'src/utils/tauri-api.ts',
  // lanchat 前端（移植自 DumKing/lanchat，2026-12-03）：用 plugin-dialog 的
  // open() 选文件发送。它是完整第三方前端，不依赖 SuperTool 的 confirmDialog
  // 封装；且只用到 open（选文件），不涉及 confirm 类破坏性操作确认。
  'src/lanchat/LanChatApp.vue',
  // LocalSend 面板：只用 openPath 打开已接收文件，不涉及 confirm 类破坏性操作。
  'src/views/lanshare/LocalSendPanel.vue',
  // VPNManager：两处 `open()` 前都加了 `if (!isTauri()) { toast.warning(...); return }`
  // 的显式分支（Web 端如实告知「不支持按路径导入」而非静默无反应），
  // 因此保留插件原生调用是安全的。
  'src/views/vpn/VPNManager.vue',
])

function relOf(key: string): string {
  // key 相对本文件（src/utils/__tests__/），按实际上跳层数回溯
  const here = 'src/utils/__tests__'
  const parts = here.split('/')
  let ups = 0
  let rest = key
  while (rest.startsWith('../')) {
    ups++
    rest = rest.slice(3)
  }
  return [...parts.slice(0, Math.max(0, parts.length - ups)), rest].join('/')
}

describe('Tauri 插件调用的跨端安全', () => {
  const files = Object.entries(MODULES)
    .map(([k, code]) => ({ rel: relOf(k), code }))
    .filter(x => x.rel.startsWith('src/'))
    .filter(x => !x.rel.endsWith('.d.ts'))

  it('扫描范围有效（防 glob 写错导致空转）', () => {
    expect(files.length).toBeGreaterThan(50)
    expect(files.some(f => f.rel.endsWith('.vue'))).toBe(true)
  })

  it('不得直接调用插件对话框 API（应走 @/utils/confirmDialog）', () => {
    const offenders: string[] = []
    for (const { rel, code } of files) {
      if (ALLOWED.has(rel)) continue
      // 精度要求：只有**从 plugin-dialog / plugin-opener 导入了该名字**的文件，
      // 才算误用插件对话框。否则会把「同名但语义不同」的调用误报进来 ——
      // 例如 `useGitManager.ts` 只导入 plugin-fs，它的 `confirm()` 是
      // **浏览器原生** window.confirm（那是另一类问题：Tauri 里被屏蔽，
      // 见本文件末尾的说明），不该被本规则命中。
      const imports = code.match(/import\s*\{([^}]*)\}\s*from\s*['"]@tauri-apps\/plugin-(dialog|opener)['"]/g) || []
      const importedNames = new Set<string>()
      for (const imp of imports) {
        const inner = imp.split('{')[1].split('}')[0]
        for (const raw of inner.split(',')) {
          // `open as tauriOpen` 取别名后的本地名
          const parts = raw.trim().split(/\s+as\s+/)
          const local = (parts[1] ?? parts[0]).trim()
          if (local) importedNames.add(local)
        }
      }
      if (importedNames.size === 0) continue
      const stripped = code
        .split('\n')
        .filter((l: string) => !/^\s*(\/\/|\*|\/\*)/.test(l))
        .join('\n')
      for (const name of importedNames) {
        const call = new RegExp(`(?<![\\w.])${name}\\s*\\(`)
        if (call.test(stripped)) {
          offenders.push(`${rel} 直接调用了插件的 ${name}()`)
        }
      }
    }
    expect(
      offenders,
      `以下文件直接调用 Tauri 插件对话框 API，Web 端会静默失效（点了没反应）：\n` +
        `  ${offenders.join('\n  ')}\n\n` +
        `请改用 @/utils/confirmDialog 的 confirmDialog / openDialog / saveDialog / openExternal。\n` +
        `若确有例外，加入本测试的 ALLOWED 并写明理由。`
    ).toEqual([])
  })
})

/*
 * 本规则**不覆盖**的一类问题，单独记在这里以免被误认为已解决：
 *
 * `src/composables/useGitManager.ts` 用的是**浏览器原生** `window.confirm()`
 * （删除分支 / 删除远程仓库 / 删除远程分支等）。
 * 它在 Web 端正常，但在**桌面端 Tauri webview 里被静默屏蔽**
 * （CLAUDE.md 已记：原生 confirm()/prompt() 不弹窗、返回 false）
 * —— 即桌面端这些删除操作**永远不会执行**。
 *
 * 与本轮修的「插件对话框在 Web 端静默失效」正好是**镜像**：
 * 一个是桌面能用/Web 不能用，另一个反过来。两者合起来意味着
 * **确认框必须走跨端封装**，任选原生或插件都会漏一端。
 *
 * 未一并改动的原因：那是独立的一处（3 个函数），且属于桌面端行为变更，
 * 需要单独验证；已列为待办。
 */
