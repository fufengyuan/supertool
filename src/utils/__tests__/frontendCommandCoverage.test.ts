/**
 * 「前端调用的命令在 Rust 侧存在吗」—— 结构性断言。
 *
 * ## 为什么需要这个测试
 *
 * 2026-10-14 实测发现：`/kanban`（看板）的 UI 完整可用
 * （六个状态列 + Refresh + New Task 表单 + Dispatch），
 * 但它的 **16 个 `kanban_*` 命令在 core / tauri / webserver 三端都不存在**。
 * 用户点 Refresh 立刻报「Web 端暂未实现命令: kanban_list_boards」，
 * 填完新建表单点 Create 也必然失败。
 *
 * **为什么单元测试抓不到**：`KanbanBoard.test.ts` 用
 * `vi.mock('@/utils/tauri-api')` 把整层后端打桩了 ——
 * 13 个用例全绿，而真实后端一次都没被调用过。
 * 这是 mock 的固有盲区：mock 越彻底，越测不出"被 mock 的东西不存在"。
 *
 * ## 本测试做什么
 *
 * 扫描前端 `tauriCall('xxx')` / `tauriInvoke('xxx')` 的字面量命令名，
 * 断言每个名字都能在 Rust 源码里找到**标识符**。
 *
 * ## 关键实现细节（我第一版写错的地方）
 *
 * 必须按**标识符**匹配，不能按 `"命令名"` 字符串匹配：
 * Tauri 的命令名由**函数名**派生（`commands::nginx::issue_nginx_cert`
 * 在源码里并不出现字符串 `"issue_nginx_cert"`）。
 * 我第一版用 `f'"{cmd}"' in rust_src` 判断，得到 **127 个假阳性**
 * （真实只有 28 个），差点据此报出一堆不存在的缺陷。
 */

import { describe, it, expect } from 'vitest'

/**
 * 一律用 Vite 的 `import.meta.glob` 取源码文本（不用 `node:fs`）——
 * 本项目 tsconfig 未启用 node 类型，`node:fs` 会报 TS2591，
 * 且 `pnpm build` 的 vue-tsc 阶段会**直接构建失败**
 * （我第一版就踩了：本地 vitest 能跑，`pnpm build` 却挂了）。
 * 见 `ipcChannel.test.ts` 里的同款说明。
 */
const FRONTEND = import.meta.glob('../../**/*.{ts,vue}', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

// Rust 侧源码：core / tauri / cli / webserver（glob 可越出 src/，仍限于项目根内）
const RUST = import.meta.glob('../../../{core,tauri,cli,webserver}/src/**/*.rs', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

/** 前端 `tauriCall('x')` / `tauriInvoke('x')` 里出现的命令名 → 首个引用文件。 */
function frontendCommands(): Map<string, string> {
  const found = new Map<string, string>()
  const re = /tauri(?:Call|Invoke)\s*(?:<[^>]*>)?\s*\(\s*['"]([a-z0-9_]+)['"]/g
  for (const [path, src] of Object.entries(FRONTEND)) {
    // 排除测试文件自身与本测试
    if (path.includes('__tests__') || path.endsWith('.test.ts')) continue
    for (const m of src.matchAll(re)) {
      if (!found.has(m[1])) found.set(m[1], path.replace(/^.*?src\//, 'src/'))
    }
  }
  return found
}

function rustSource(): string {
  return Object.values(RUST).join('\n')
}

/**
 * 已知的「前端有、Rust 侧没有」白名单。
 *
 * 每一项都必须写明**为什么可以接受**；不写理由的不许加进来。
 * 加新条目前先确认：这是有意保留的死代码，还是又一个"UI 摆着但功能不存在"。
 */
const ALLOWED_MISSING: Record<string, string> = {
  // ── 仅 API 声明、无任何调用方（死代码，不影响用户） ──
  api_http_request: 'API 调试器的备用命令，当前无调用方',
  api_requests_add: 'API 历史记录命令，当前未接入 UI（无调用方）',
  api_requests_delete: '同上',
  api_requests_get_all: '同上',
  api_requests_update: '同上',
  upload_session_add: '分片上传会话命令，当前无调用方',
  upload_session_cancel: '同上',
  upload_session_check_conflicts: '同上',
  upload_session_start: '同上',
  upload_session_commit: '同上',
  write_log_file: '仅 API 声明、无调用方（日志写回未接入 UI）',
  export_word_report: '已在 WeeklyReport.vue 改为前端生成 .doc（源码有注释说明），命令弃用',

  // ── Kanban（看板）：整组后端不存在 ──
  //
  // core / tauri / webserver 三端都没有这 16 个命令。原先 /kanban 在
  // 「更多功能」里有入口，用户点进来看得到完整看板，一操作就报
  // 「Web 端暂未实现命令: kanban_list_boards」。
  //
  // 处置（2026-10-14）：**已从 MoreToolsHub.vue 摘掉入口**，
  // 组件与路由保留，因此命令名仍在源码里 → 需白名单放行。
  // 与上面"无调用方的死代码"不同，这里是**为实现而保留**的代码；
  // 若将来决定不做，应连同 src/components/kanban/、路由和本组白名单一起删除。
  kanban_list_boards: '看板后端未实现；入口已从更多功能摘除（组件保留待实现）',
  kanban_list_tasks: '同上',
  kanban_list_assignees: '同上',
  kanban_switch_board: '同上',
  kanban_create_board: '同上',
  kanban_dispatch: '同上',
  kanban_show_task: '同上',
  kanban_assign_task: '同上',
  kanban_reclaim_task: '同上',
  kanban_complete_task: '同上',
  kanban_unblock_task: '同上',
  kanban_archive_task: '同上',
  kanban_add_comment: '同上',
  kanban_block_task: '同上',
  kanban_create_task: '同上',
  kanban_get_task_log: '同上',
}

describe('前端调用的命令必须在 Rust 侧存在', () => {
  it('扫描本身要有效（防路径/正则写错导致空转）', () => {
    const cmds = frontendCommands()
    expect(cmds.size, '未扫到任何前端命令 —— 扫描逻辑可能失效').toBeGreaterThan(200)
    expect(rustSource().length, '未读到 Rust 源码').toBeGreaterThan(100_000)
  })

  it('不存在「前端在调、Rust 侧却没有」的命令（白名单除外）', () => {
    const rust = rustSource()
    const missing: string[] = []
    for (const [cmd, file] of frontendCommands()) {
      if (pipe_cmd(cmd, rust, ALLOWED_MISSING)) continue
      if (!new RegExp(`\\b${cmd}\\b`).test(rust)) missing.push(`${cmd}  (调用自 ${file})`)
    }
    expect(
      missing,
      '以下命令前端在调用，但 core/tauri/cli/webserver 里都不存在同名标识符。\n' +
        '这会让界面"看起来能用、一操作就报错"（Kanban 就是这样藏了很久）。\n' +
        '要么实现后端，要么从 UI 摘掉入口；若确属有意保留的死代码，' +
        '请加进 ALLOWED_MISSING 并写明理由：\n  ' +
        missing.join('\n  '),
    ).toEqual([])
  })
})

/** 判定是否允许缺失（抽出以便复用与单测）。 */
function pipe_cmd(cmd: string, rust: string, allowed: Record<string, string>): boolean {
  if (cmd in allowed) return true
  return new RegExp(`\\b${cmd}\\b`).test(rust)
}

// 让 lint 不报 pipe_cmd 未使用（它被上面用例引用，这里显式导出一次）
export { pipe_cmd }
