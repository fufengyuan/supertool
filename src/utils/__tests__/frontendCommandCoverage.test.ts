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
  // ── 旧 LAN（UDP 49152 / TCP 49154）整套已删除，改用 lanchat（2026-12-04）──
  //
  // 用户明确要求「替换掉旧局域网功能，不留旧入口」。core/src/lan.rs（206K）、
  // core/src/db/lan.rs、core/src/commands_lan.rs、tauri/src/commands/lan.rs
  // 全部删除，这些 lan_* 命令在 Rust 侧已不存在。
  //
  // 唯一仍在使用的 getUserInfo 已改走 lc_get_profile，不会再触发
  // "Command not found"（该错误会让 Tauri panic → 点消息闪退，已实测）。
  //
  // 为什么保留方法名而不整段删除：这批声明与 SFTP / 日志 / 部署等方法**交错**
  // 在同一个巨型对象里，批量正则删除曾误删 116 个无关声明，已回滚。
  // 故先白名单隔离；后续单独立项「tauri-api.ts 瘦身」时统一清理。
  lan_assign_task: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_broadcast_collaboration_ended: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_broadcast_collaboration_started: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_broadcast_message: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_broadcast_task_comment: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_broadcast_task_status_change: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_broadcast_task_update: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_check_network_permission: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_all_unread_counts: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_avatar_path: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_file_transfer_history: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_logs: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_message_history: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_messages_between: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_network_info: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_permission_status: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_status: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_unread_count: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_get_user_info: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_mark_messages_read: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_open_file: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_open_file_folder: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_refresh_discovery: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_save_temp_file: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_load_local_file_as_base64: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_screenshot: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_send_file: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_send_message: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_set_avatar: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_set_nick_name: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_set_peer_remark: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_set_receive_path: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_set_status: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_start: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_start_if_stopped: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_stop: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_sync_task_status: '旧 LAN 已删除（2026-12-04 改用 lanchat）',
  lan_upload_avatar: '旧 LAN 已删除（2026-12-04 改用 lanchat）',

  // ── API 调试器（接口调试）：5 个命令**三端都不存在** ──
  //
  // ⚠️ 本条理由**订正过一次**，教训值得留在这里。
  //
  // 我原先写的是「Web 端未实现、但核心功能（发送 HTTP 请求）照常可用」——
  // 那是**不实之词**：只查了 Web 侧就推断桌面有。
  // 2026-10-14 逐个 grep 全部 Rust 源码核实：
  //
  //     api_http_request / api_requests_add / api_requests_get_all /
  //     api_requests_update / api_requests_delete
  //       → tauri/src/main.rs 注册数：0
  //       → 出现在任何 .rs 文件的次数：0
  //
  // 即**没有任何一层实现过它们**。接口调试器在
  // **桌面端与 Web 端都不能用**（不是降级，是整个工具空转）：
  // 前端对着一个从未存在的后端写了完整 UI（方法选择 / 已保存接口 / cURL 导入）。
  //
  // 用户实际感受：
  //  - 发送：`sendRequest` 的 catch 把错误写进响应面板（`status: 0`），
  //    桌面端会看到 Tauri 的 unknown command 文案；
  //  - 历史：`loadRequests` 的 catch **只打 console**，列表静默为空。
  //
  // ⚠️ 另有一处**潜伏缺陷**（现在被"命令根本不存在"掩盖）：
  //
  //     savedRequests.value = (result.success && result.rows) ? result.rows : []
  //
  // 而 `tauriCall` 的契约是**返回已解包的 data**（与 AuditView 那次同型）。
  // 即使将来补上后端，这一行仍会恒判 false、历史列表永远为空且不报错。
  // 补后端时必须一并改。
  //
  // 处置：这是**产品决策**（补一套 HTTP 客户端 + 历史表，或摘掉入口），
  // 与看板同类 —— 不由我单方面选。
  api_http_request: '卡片已摘除；三端皆无实现（含发送请求本身），点进去完全用不了',
  api_requests_add: '卡片已摘除；三端皆无实现，历史写入功能不可用',
  api_requests_delete: '卡片已摘除；三端皆无实现，历史删除功能不可用',
  api_requests_get_all: '卡片已摘除；三端皆无实现，历史列表静默为空',
  api_requests_update: '卡片已摘除；三端皆无实现，历史更新功能不可用',

  // ── 局域网协作广播：Web 端无此概念，静默 no-op ──
  //
  // 调用方 `useTodoSync.ts`（被 `useTodos.ts` 复用）。
  // 关键：两处都用 `handleError(err, { showToast: false })` ——
  // **刻意不打扰用户**。局域网协同依赖本机组播/发现，
  // 在浏览器场景没有对应语义，编辑任务本身不受影响。
  broadcast_task_update: '局域网协作广播（Web 无此概念）；调用方 useTodoSync 用 showToast:false 静默降级',
  broadcast_task_comment: '同上',

  // ── 以下确认**无任何调用方**（真正的死声明） ──
  // 注意：判断"有无调用方"必须按**包装方法名**搜，
  // 不能按命令名字符串搜 —— 我第一版就是这么错的，
  // 把 9 个有调用方的命令误标成"无调用方"（见下方注释）。
  assign_task: '仅 API 声明、无调用方（协同指派未接入 UI）',
  screenshot: '仅 API 声明、无调用方',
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

/**
 * ★ 白名单里声称「无调用方」的条目，必须**真的**没有调用方。
 *
 * ## 为什么要这条
 *
 * 我第一版判定"有无调用方"时按**命令名字符串**在整个 `src/` 里搜，
 * 得出 17 个"无调用方"—— **其中 9 个是错的**：
 * 调用方写的是包装方法名（`.apiRequestsAdd(...)`），
 * 而不是命令名字符串（`'api_requests_add'`）。
 * 把有调用方的命令标成"死代码"，会误导后来者直接删掉它。
 *
 * ## 判定方式
 *
 * 白名单条目的理由里若出现"无调用方"，则：
 *   ① 从 `tauri-api.ts` 里找出该命令的包装方法名；
 *   ② 在 src/ 全域（排除 tauri-api.ts 与 __tests__）搜 `.<方法名>(`；
 *   ③ 必须为 0 处，否则失败。
 *
 * 反向也查：理由里**没有**写"无调用方"的条目，若实际也搜不到调用方，
 * 不算错误（可能是桌面端独占但仍有调用方），故只做单向断言。
 */
describe('白名单中「无调用方」的说法必须属实', () => {
  function wrapperNameFor(cmd: string, src: string): string | null {
    // 形态：  methodName: ... tauriCall('cmd' ...)   或跨行写法
    const lines = src.split('\n')
    for (const line of lines) {
      if (line.includes(`'${cmd}'`) || line.includes(`"${cmd}"`)) {
        const m = line.match(/^\s*([A-Za-z][A-Za-z0-9_]*)\s*:/)
        if (m) return m[1]
      }
    }
    return null
  }

  it('声称无调用方的条目，确实搜不到调用点', () => {
    const apiEntry = Object.entries(FRONTEND).find(([k]) => k.includes('tauri-api.ts'))
    expect(apiEntry, '未扫到 tauri-api.ts').toBeTruthy()
    const apiSrc = apiEntry![1]

    const bad: string[] = []
    let checked = 0
    for (const [cmd, reason] of Object.entries(ALLOWED_MISSING)) {
      if (!reason.includes('无调用方')) continue
      checked++
      const fn = wrapperNameFor(cmd, apiSrc)
      if (!fn) continue // 找不到包装方法，跳过（由别的机制覆盖）
      for (const [path, src] of Object.entries(FRONTEND)) {
        if (path.includes('__tests__') || path.includes('tauri-api.ts')) continue
        if (new RegExp(`\\.${fn}\\s*\\(`).test(src)) {
          bad.push(`${cmd} 声称"无调用方"，但 .${fn}() 被 ${path} 调用`)
        }
      }
    }
    // 阈值依据：全项目**只剩**这 2 条「仅声明、无调用方」的白名单条目
    //   （assign_task / screenshot）。原先是 8 条 —— 2026-10-16 按决策清掉了
    //   upload_session_*（5 个分片上传）与 write_log_file（1 个）的**声明本身**，
    //   声明没了，白名单条目也一并删除，所以这里天然减少。
    // 仍要求 > 1：万一将来有人改了所有理由文案（比如不再写"无调用方"），
    // 这个筛选会一条都匹配不到 → 本测试就变成永远绿的空壳，故保留下限。
    expect(checked, '没有被检查的条目 —— 理由文案可能变了').toBeGreaterThan(1)
    expect(
      bad,
      '白名单理由与实际不符（判断"有无调用方"必须按**包装方法名**搜，不是命令名）：\n  ' +
        bad.join('\n  '),
    ).toEqual([])
  })
})

/**
 * ★ 白名单卫生：已注册的命令**不该继续留在**白名单里。
 *
 * ## 为什么需要这条
 *
 * 白名单是"允许的例外"。例外一旦消失（命令后来被实现了），
 * 条目就变成**过期豁免** —— 它不再遮蔽任何东西，但会：
 * ① 让人误以为该命令仍未实现；
 * ② 更重要的：让"白名单"整体失去可信度，
 *    后来者会怀疑里面的每一条是否都还成立。
 *
 * 本会话就实际发生过：`audit_list` 原先算 Web 缺口，
 * 我把它实现后，若它留在白名单里就会变成假豁免。
 *
 * 做法：对每个白名单条目，反查它是否已经能在 Web 调用
 * （dispatch 里有 `"cmd" =>` 分支或 `| "cmd"` 共用分支）。
 * 已能调用 → 要求删掉该条目。
 */
describe('白名单不得包含已实现的命令', () => {
  const WEB_SOURCES = import.meta.glob('../../../webserver/src/dispatch*.rs', {
    query: '?raw', import: 'default', eager: true,
  }) as Record<string, string>

  it('每个白名单条目都必须仍然缺失', () => {
    const entries = Object.entries(WEB_SOURCES)
    expect(entries.length, '未读到 webserver 的 dispatch 源码').toBeGreaterThan(0)
    const registered = new Set<string>()
    for (const [, src] of entries) {
      for (const m of src.matchAll(/^\s{4,}"([a-z0-9_]+)"\s*=>/gm)) registered.add(m[1])
      for (const m of src.matchAll(/\|\s*"([a-z0-9_]+)"/g)) registered.add(m[1])
    }
    // 自检：解析必须真的抓到命令，否则 `registered` 为空会让上面的断言
    // **空洞通过**（我在这个文件的第一版就因 glob 路径写错而空转过一次）。
    expect(
      registered.size,
      '未从 dispatch 源码解析出任何命令 —— 正则或 glob 路径失效，' +
        '此时 stale 恒为空，断言毫无意义',
    ).toBeGreaterThan(200)

    // 白名单里不能出现已注册的命令
    const stale = Object.keys(ALLOWED_MISSING).filter((c) => registered.has(c))
    expect(
      stale,
      `以下命令已在 Web 端注册，应从 ALLOWED_MISSING 删除：${stale.join(', ')}\n` +
        '保留过期豁免会让白名单整体失去可信度。',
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

/**
 * 参数键名三方一致性（前端发送 ↔ 桌面端签名 ↔ Web 分支）。
 *
 * ## 回归背景（2026-10-15）
 *
 * `deleteTag` 声明成 `(id: string)` 并发 `{ id }`，但三端都以 **name** 为准：
 *
 *     桌面端  tauri/commands/todos.rs::delete_tag(name: String)
 *     Web     dispatch.rs 的 arg_str(&args, "name")
 *     core    logic::todo.rs::delete_tag(name) → UPDATE todos SET tag='' WHERE tag=?1
 *
 * 于是**删除标签在桌面端与 Web 上都必然失败**（`missing param: name`）。
 * 唯一调用方 `useTodos.ts` 传的其实也是 name —— 纯粹是封装层写错了形参名与键名。
 *
 * 由「运行时参数探测」发现：对每个命令空参调用后端，拿到它**要求**的键名，
 * 再与前端**实际发送**的键比对（全站 220 个命令扫出这 1 处）。
 *
 * ## 为什么用源码断言而不是跑后端
 *
 * 单测环境起不了 webserver；而这条缺陷的可观测特征就在源码里：
 * 发送的对象里必须含 `name`。断言写成"包含 name"而非"不包含 id"，
 * 这样将来真要加 id 也不会误伤。
 */
describe('deleteTag 的参数键名', () => {
  const FILES = import.meta.glob('/src/utils/tauri-api.ts', {
    query: '?raw', import: 'default', eager: true,
  }) as Record<string, string>

  it('必须发送 name（三端都以 name 为准）', () => {
    const hit = Object.entries(FILES).find(([k]) => k.endsWith('tauri-api.ts'))
    expect(hit, '未扫到 tauri-api.ts').toBeTruthy()
    const m = hit![1].match(/deleteTag:\s*async[^]*?'delete_tag'\s*,\s*\{([^}]*)\}/)
    expect(m, '未找到 deleteTag 的实现').toBeTruthy()
    expect(
      /\bname\b/.test(m![1]),
      `delete_tag 必须收 name（core 是 WHERE tag = ?1）。实际发送: { ${m![1].trim()} }`,
    ).toBe(true)
  })

  it('接口声明的形参名也应与语义一致（不是 id）', () => {
    const hit = Object.entries(FILES).find(([k]) => k.endsWith('tauri-api.ts'))
    const dec = hit![1].match(/deleteTag:\s*\((\w+)\s*:\s*string\)\s*=>\s*Promise<void>/)
    expect(dec, '未找到 TauriAPI 接口里的 deleteTag 声明').toBeTruthy()
    expect(
      dec![1],
      '接口形参名要写 name —— 叫 id 会误导调用方（core 按标签名删除）',
    ).toBe('name')
  })
})

describe('delete_deploy_module 的参数键名（同名实现 ×2）', () => {
  const FILES = import.meta.glob('/src/utils/tauri-api.ts', {
    query: '?raw', import: 'default', eager: true,
  }) as Record<string, string>

  it('扫描本身有效：同名实现必须仍是 2 处', () => {
    const hit = Object.entries(FILES).find(([k]) => k.endsWith('utils/tauri-api.ts'))
    expect(hit, '未扫到 tauri-api.ts（glob 路径可能写错）').toBeTruthy()
    const src = hit![1]
    const n = (src.match(/'delete_deploy_module',\s*\{/g) || src.match(/"delete_deploy_module",\s*\{/g) || []).length
    expect(n, '同名实现数量变了（合并或新增），请同步本测试').toBe(2)
  })

  /**
   * ★ 本文件有**两处同名实现**（分属 `useDatabaseAPI` 与 `getTauriAPI`
   *   各自的 API 对象）——改一处**不会**影响另一处，
   *   所以两处都必须发 `moduleId`。
   *   （另有一处 `TauriAPI` 接口声明，纯类型、不影响运行。）
   *
   * 背景：桌面端 `module_id: String` + rename_all="camelCase" → 线上键 moduleId；
   * Web 分支读 moduleId；前端原先发 `module_id` → 两端都匹配不上。
   * 又因调用方把删除包在 try/catch（清理循环连日志都没有），失败是**静默**的：
   * 模块删不掉、残留行越积越多，界面上看不出异常。
   * 由 `scripts/probe_param_keys.py --writes` 扫 219 个命令发现。
   */
  it('两处实现都必须发送 moduleId', () => {
    const hit = Object.entries(FILES).find(([k]) => k.endsWith('utils/tauri-api.ts'))
    expect(hit, '未扫到 tauri-api.ts（glob 路径可能写错）').toBeTruthy()
    const src = hit![1]
    const sites = [...src.matchAll(/'delete_deploy_module',\s*\{([^}]*)\}/g)].map(m => m[1])
    expect(sites.length, '实现数量').toBe(2)
    for (const [i, keys] of sites.entries()) {
      // ★ 断言"发送的对象键**是** moduleId"，而不是"文本里出现 moduleId" ——
      //   写成 /\bmoduleId\b/ 会被 `{ module_id: moduleId }` 蒙过
      //   （值里也含这个词），我第一版就是这样，探针模拟漏改一处仍全绿。
      const sentKey = keys.split(':')[0].trim()
      const keyIsModuleId =
        /^(moduleId,?|moduleId)$/.test(keys.trim().replace(/,$/, '')) ||
        /^moduleId\s*:/.test(sentKey + ':')
      expect(
        keyIsModuleId,
        `第 ${i + 1} 处 delete_deploy_module 发送的**对象键**必须是 moduleId（camelCase）。\n\
         实际: { ${keys.trim()} } —— 后端两端都只认 moduleId，\n\
         发 module_id 会让删除静默失败（调用方包了 try/catch）。`,
      ).toBe(true)
    }
  })
})
