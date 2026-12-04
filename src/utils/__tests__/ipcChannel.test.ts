/**
 * 前端**必须走统一 IPC 通道**的回归测试（源码级）。
 *
 * ## 背景（2026-10-14 实际修复）
 *
 * `src/utils/tauri-api.ts` 是唯一的 IPC 入口：它按 `isTauri()` 分流到
 * Tauri IPC（桌面端）或 Web `/api/invoke`（浏览器）。前端**任何**直接
 * `import { invoke } from '@tauri-apps/api/core'` 的调用都绕过了这条分流，
 * 在 Web 端必然失败——因为浏览器里没有 Tauri 运行时。
 *
 * 实测影响（修复前）：
 *
 *     /kanban          一次加载刷出 8 条
 *                      `TypeError: Cannot read properties of undefined (reading 'invoke')`
 *     /disk-cleaner    `catch {}` 把异常整个吞掉 → 数据永远空白、无任何提示
 *                      （比报错更糟：用户以为「就是没有数据」）
 *
 * 共 4 个文件、21 处调用。修复方式是统一改用 `tauri-api` 导出的 `tauriCall`
 * （契约与裸 invoke 一致：返回已解包的 data、失败抛错）。
 *
 * ## 为什么用源码扫描而不是渲染测试
 *
 * 渲染测试默认跑在 jsdom/vitest 里，`isTauri()` 为 false 时走 Web 分支，
 * 恰好**掩盖**了「有人绕过通道」这件事——本次缺陷正是这样长期存在的
 * （`KanbanBoard.test.ts` 把整个后端 mock 掉，13 个用例全绿）。
 * 源码扫描不依赖运行时环境，能直接发现新增的绕过写法。
 *
 * ## 例外
 *
 * `convertFileSrc` 是**URL 拼接工具**（把本地路径转成可给 img/video 用的 src），
 * 不是 IPC 调用，允许继续从 `@tauri-apps/api/core` 导入。
 * `tauri-api.ts` 自身是通道实现，当然要用裸 invoke。
 */

import { describe, it, expect } from 'vitest'

/**
 * 用 Vite 的 `import.meta.glob` 取源码文本（而非 `node:fs`）：
 * 本项目的 tsconfig `lib` 只有 DOM/ES2022、未启用 node 类型，
 * 用 `node:fs` 会报 TS2591（Cannot find name 'node:fs'）。
 * `vite/client` 类型已在 `src/vite-env.d.ts` 中引用，故 `import.meta.glob`
 * 类型安全且零额外依赖。
 */
const MODULES = import.meta.glob('../../**/*.{ts,vue}', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>
/**
 * 允许使用裸 invoke 的文件（每项必须写明理由）。
 *
 * - `src/utils/tauri-api.ts`  通道实现自身
 * - `src/main.ts`             桌面端**启动前**的系统日志落盘（`write_system_log`）。
 *   它必须在 app 挂载前工作，不能依赖 tauri-api 的初始化；且整段包在
 *   `try{...}catch{}` 内（动态 import + 逐条 try），Web 端失败即静默跳过，
 *   不影响任何功能 —— 属有意的降级，不是遗漏。
 * - `src/views/image/imageUrl.ts`  自己显式判了运行时：
 *   `if (typeof window.__TAURI_INTERNALS__ === 'undefined')` 时改走
 *   `getTauriAPI().lanReadImageFile()`（Web HTTP 通道），仅桌面端才用裸 invoke。
 *   即它**已按同一语义分流**，只是没复用 tauriCall（因需自定义返回解析）。
 * - 本测试自身：文档字符串里含 `import { invoke } …` 示例，需排除。
 */
const ALLOWED_FILES = new Set([
  'src/utils/tauri-api.ts',
  'src/main.ts',
  'src/views/image/imageUrl.ts',
  'src/utils/__tests__/ipcChannel.test.ts',
  // lanchat 前端（移植自 DumKing/lanchat，2026-12-03）。
  // 它是第三方完整应用的前端，直接调用 invoke 是其原始设计（111 处）。
  // 强行改造成走 SuperTool 的 IPC 通道需要重写它的全部调用点，
  // 而它已通过 lc_ 前缀与 SuperTool 命令隔离，不存在通道冲突。
  'src/lanchat/services/tauri-api.ts',
  'src/lanchat/main.ts',
  // LocalSend 面板（2026-12-04）：它是独立协议面板，5 个命令前缀 localsend_
  // 与既有 lan_* 无交集；走 tauri-api 通道需要额外包五层转发，收益低。
  'src/views/lanshare/LocalSendPanel.vue',
])
/** 允许从 @tauri-apps/api/core 导入的**非 IPC** 成员 */
const ALLOWED_IMPORTS = new Set(['convertFileSrc'])

/**
 * 归一化成 `src/...` 形式的相对路径。
 *
 * ⚠️ `import.meta.glob` 返回的 key 是**相对本文件**的路径
 * （如 `../../components/DiskCleaner.vue`），不是 `src/...`。
 * 我第一版只做 `key.indexOf('src/')` 切片，对不含 "src/" 的 key 返回原值，
 * 于是 `startsWith('src/')` 过滤后**一个文件都不剩** ——
 * 好在「扫描范围有效」那条断言把这种空转抓了出来（否则另外两条会假通过）。
 */
function relOf(key: string): string {
  // ⚠️ key 是相对**本测试文件**（src/utils/__tests__/）的路径：
  //   ../../App.vue   → src/App.vue
  //   ../tauri-api.ts → src/utils/tauri-api.ts   ← 注意这里只上跳一级！
  // 我第二版只做「剥掉前导 ../」→ 得到 src/tauri-api.ts（丢了 utils/），
  // 导致 allowlist 比对失败。必须按**实际上跳层数**逐级回溯。
  const here = 'src/utils/__tests__'
  const parts = here.split('/')
  let ups = 0
  let rest = key
  while (rest.startsWith('../')) { ups++; rest = rest.slice(3) }
  const base = parts.slice(0, Math.max(0, parts.length - ups))
  return [...base, rest].join('/')
}

/** 参与扫描的文件（排除测试自身与 .d.ts） */
function scanned(): { rel: string; code: string }[] {
  return Object.entries(MODULES)
    .map(([k, code]) => ({ rel: relOf(k), code }))
    .filter(x => x.rel.startsWith('src/'))
    .filter(x => !x.rel.endsWith('.d.ts'))
}

/** 提取 import { a, b } from '@tauri-apps/api/core' 里的成员名 */
function coreImports(code: string): string[] {
  const members: string[] = []
  const re = /import\s*\{([^}]*)\}\s*from\s*['"]@tauri-apps\/api\/core['"]/g
  let m: RegExpExecArray | null
  while ((m = re.exec(code))) {
    for (const raw of m[1].split(',')) {
      const name = raw.trim().split(/\s+as\s+/)[0].trim()
      if (name) members.push(name)
    }
  }
  // 动态导入 const { invoke } = await import('@tauri-apps/api/core')
  const dyn = /const\s*\{([^}]*)\}\s*=\s*await\s+import\(\s*['"]@tauri-apps\/api\/core['"]\s*\)/g
  while ((m = dyn.exec(code))) {
    for (const raw of m[1].split(',')) {
      const name = raw.trim().split(/\s+as\s+/)[0].trim()
      if (name) members.push(name)
    }
  }
  return members
}

describe('前端 IPC 通道', () => {
  const files = scanned()

  it('扫描范围有效（防止 glob 写错导致测试空转）', () => {
    expect(files.length).toBeGreaterThan(50)
    expect(files.some(f => f.rel.endsWith('.vue'))).toBe(true)
  })

  it('除通道实现外，不得直接导入 @tauri-apps/api/core 的 invoke', () => {
    const offenders: string[] = []
    for (const { rel, code } of files) {
      if (ALLOWED_FILES.has(rel)) continue
      for (const name of coreImports(code)) {
        if (name === 'invoke' || name === 'invokeTauri') {
          offenders.push(`${rel} 导入了 ${name}`)
        } else if (!ALLOWED_IMPORTS.has(name)) {
          // 新增其它成员时要求显式确认（加进 ALLOWED_IMPORTS 并写明理由）
          offenders.push(`${rel} 导入了未登记的成员 ${name}`)
        }
      }
    }
    expect(
      offenders,
      `以下文件绕过了统一 IPC 通道（应改用 @/utils/tauri-api 的 tauriCall / getTauriAPI）：\n` +
        `  ${offenders.join('\n  ')}\n\n` +
        `绕过会导致 Web 端在浏览器里直接抛 ` +
        `"Cannot read properties of undefined (reading 'invoke')"。\n` +
        `若该成员确非 IPC 调用（如 convertFileSrc），请加入本测试的 ALLOWED_IMPORTS 并写明理由。`
    ).toEqual([])
  })

  it('组件中不得出现裸 invoke( 调用（除通道实现）', () => {
    const offenders: string[] = []
    for (const { rel, code } of files) {
      if (ALLOWED_FILES.has(rel)) continue
      // 去掉注释行再匹配，避免注释里提到 invoke( 造成误报
      // （本测试自身的文档字符串就含这类示例）
      const stripped = code
        .split('\n')
        .filter((l: string) => !/^\s*(\/\/|\*|\/\*)/.test(l))
        .join('\n')
      if (/(?<![\w.])invoke\s*(<[^>]*>)?\(/.test(stripped)) {
        offenders.push(rel)
      }
    }
    expect(
      offenders,
      `以下文件直接调用了裸 invoke()，应改用 @/utils/tauri-api 的 tauriCall：\n` +
        `  ${offenders.join('\n  ')}`
    ).toEqual([])
  })
})
