import { describe, it, expect } from 'vitest'

/**
 * 局域网聊天「实时性」接线回归防线（源码级断言）。
 *
 * 事故（2026-10-30 修复）：
 *   对端发来的消息已写入 SQLite，但界面上不出现，**必须关掉对话框重开**才看得到。
 *
 *   根因有两处叠加：
 *   1. `auto_start_lan` 先 `set_lan_emitter`、后 `auto_start_lan_core`。
 *      启动前单例内部还是 None，set_lan_emitter 直接 Err（"LAN 服务未启动"），
 *      emitter 从未注入。线程随后以 None 启动。
 *   2. 接收/心跳/TCP 线程在启动时**快照** emitter 值
 *      （`self.emitter.lock().unwrap().clone()`），即使后来注入成功，
 *      线程手里的仍是 None → 事件永远不发。表现即「落库但不刷新」。
 *
 * 修复：emitter 改为 `Arc<Mutex<Option<Arc<dyn LanEmitter>>>>`，线程只拿句柄、
 *       每次发事件现读；并修正注入时序（启动后再 attach）。
 *
 * 为什么用源码级断言：这段逻辑跨 Rust 线程 + Tauri 事件桥，端到端测试需要两台机器
 * 与真实 UDP/TCP；而这里要锁死的恰恰是「写法」本身（快照 vs 现读、注入先后），
 * 源码断言能精确定位回退点，且跑得快。
 *
 * ⚠️ 读源码必须用 `import.meta.glob('?raw')`，**不能用 `node:fs`** ——
 *    tsconfig 未启用 node 类型，`vue-tsc` 会报 TS2591，直接让 `pnpm build` 失败
 *    （见 src/utils/__tests__/frontendCommandCoverage.test.ts 的同类注释）。
 */

function pick(mods: Record<string, string>, label: string): string {
  const src = Object.values(mods)[0]
  if (!src) {
    throw new Error(`读不到源码：${label}（glob 路径写错？）`)
  }
  return src
}

// 注意：import.meta.glob 只接受**字面量**模式，不能包进带参函数
const CORE_LAN = pick(
  import.meta.glob('../../../../core/src/lan.rs', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'core/src/lan.rs'
)
const TAURI_LAN = pick(
  import.meta.glob('../../../../tauri/src/commands/lan.rs', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'tauri/src/commands/lan.rs'
)
const CHAT_PANEL = pick(
  import.meta.glob('../ChatPanel.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'ChatPanel.vue'
)
const LAN_USERS = pick(
  import.meta.glob('../LanUsers.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'LanUsers.vue'
)

describe('局域网实时消息：后端 emitter 必须运行时读取（不得启动快照）', () => {
  it('emitter 字段是 Arc<Mutex<…>>（线程可持句柄、运行期可变）', () => {
    expect(CORE_LAN, 'emitter 字段应为 Arc<Mutex<Option<Arc<dyn LanEmitter>>>>')
      .toContain('emitter: Arc<Mutex<Option<Arc<dyn LanEmitter>>>>')
  })

  it('接收线程持有 emitter 句柄，并在每包处理时现读', () => {
    // 句柄克隆（允许注入晚于线程启动）
    expect(CORE_LAN, 'UDP 接收线程应 Arc::clone(&self.emitter) 而非快照 clone()')
      .toContain('let recv_emitter = Arc::clone(&self.emitter);')
    // 旧写法的快照必须绝迹：启动快照 = 后来注入也永远收不到事件
    expect(CORE_LAN, '接收线程不得启动快照 emitter')
      .not.toContain('let recv_emitter = self.emitter.lock().unwrap().clone();')
    expect(CORE_LAN, '每包处理前应现读当前 emitter')
      .toContain('let cur_emitter = recv_emitter.lock().unwrap().clone();')
  })

  it('心跳线程与 TCP 线程同样不得快照 emitter', () => {
    expect(CORE_LAN).toContain('let heartbeat_emitter = Arc::clone(&self.emitter);')
    expect(CORE_LAN).toContain('let tcp_emitter = Arc::clone(&self.emitter);')
    // TCP accept 循环内每条连接现读
    expect(CORE_LAN, 'TCP accept 循环内应现读 emitter').toContain('let ah = tcp_emitter.lock().unwrap().clone();')
  })
})

describe('局域网实时消息：注入时序', () => {
  it('auto_start_lan 必须「先启动、后注入」（启动前注入必然失败）', () => {
    const fnStart = TAURI_LAN.indexOf('pub fn auto_start_lan(')
    expect(fnStart, '找不到 auto_start_lan').toBeGreaterThan(-1)
    const fnBody = TAURI_LAN.slice(fnStart, TAURI_LAN.indexOf('\n}', fnStart))
    const startIdx = fnBody.indexOf('auto_start_lan_core')
    const attachIdx = fnBody.indexOf('attach_emitter')
    expect(startIdx, 'auto_start_lan 内应有 auto_start_lan_core').toBeGreaterThan(-1)
    expect(attachIdx, 'auto_start_lan 内应有 attach_emitter').toBeGreaterThan(-1)
    expect(startIdx, '必须先 auto_start_lan_core 再 attach_emitter（反了则注入失败）')
      .toBeLessThan(attachIdx)
  })

  it('lan_start 启动前后各注入一次（覆盖「本次才创建服务」）', () => {
    const fnStart = TAURI_LAN.indexOf('pub fn lan_start(')
    const fnBody = TAURI_LAN.slice(fnStart, TAURI_LAN.indexOf('\n}', fnStart))
    const attaches = fnBody.match(/attach_emitter\(&app\)/g) || []
    expect(attaches.length, 'lan_start 需要启动前 + 启动后各注入一次').toBeGreaterThanOrEqual(2)
  })
})

describe('局域网实时消息：前端实时订阅与兜底', () => {
  it('ChatPanel 订阅 lan-message-received 并在收到后标已读', () => {
    expect(CHAT_PANEL).toContain('lanOnMessage')
    expect(CHAT_PANEL, '收到实时消息后应标记已读').toContain('lanMarkMessagesRead(props.peer!.id)')
    expect(CHAT_PANEL, '应通知未读徽标刷新').toContain("dispatchEvent(new CustomEvent('lan:reload-unread'))")
  })

  it('ChatPanel 打开期间有兜底增量刷新，且卸载时清理定时器', () => {
    expect(CHAT_PANEL, '应有兜底刷新函数').toContain('refreshLatestMessages')
    expect(CHAT_PANEL, '兜底合并必须走 mergeLatestMessages（按 id 去重 + 就地升级本地占位）')
      .toContain('mergeLatestMessages(')
    expect(CHAT_PANEL, '卸载必须清理轮询定时器（否则泄漏 + 幽灵请求）')
      .toContain('if (latestPollTimer) { clearInterval(latestPollTimer); latestPollTimer = null; }')
  })

  it('发送后的乐观消息必须采用服务端 messageId（否则同一句话回显两条）', () => {
    expect(CHAT_PANEL, '必须读取后端回传的 messageId')
      .toContain('result.messageId')
    expect(CHAT_PANEL, '拿不到服务端 id 时必须标记 _local，供兜底合并就地升级')
      .toContain('_local: true')
  })

  it('LanUsers 订阅消息事件以实时刷新未读徽标', () => {
    expect(LAN_USERS, 'LanUsers 应监听 lanOnMessage 刷新未读').toContain('lanOnMessage')
    expect(LAN_USERS, '未读刷新应防抖').toContain('unreadRefreshTimer')
    expect(LAN_USERS, '卸载必须清理未读刷新定时器').toContain('clearTimeout(unreadRefreshTimer)')
  })
})
