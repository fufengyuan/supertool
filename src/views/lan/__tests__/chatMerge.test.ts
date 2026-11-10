import { describe, it, expect } from 'vitest'
import { mergeLatestMessages, type LanChatMessage } from '../chatMerge'

/**
 * 回归：发送局域网消息后气泡**回显两条**（2026-11-10 用户报障），
 * 关掉对话框重开后正常（只读数据库，只有一条）。
 *
 * 根因：发送后本地乐观消息用随机 id，数据库行是后端生成的 `msg-<uuid>`；
 * 兜底增量刷新按 id 去重 → 同一行被当成新消息又追加一条。
 * 修复后：后端回传 messageId（主路径 id 对齐）；即使拿不到 id，
 * `_local` 占位消息也会被就地升级，而不是新增气泡。
 */

const localMsg = (over: Partial<LanChatMessage> = {}): LanChatMessage => ({
  id: 'local-random-uuid',
  fromUserId: 'me',
  fromUserName: '我',
  toUserId: 'peer-1',
  content: '兑换卡',
  type: 'text',
  createdAt: '2026-11-10T09:00:00.000Z',
  ...over,
})

const dbRow = (over: Partial<LanChatMessage> = {}): LanChatMessage => ({
  id: 'msg-server-1',
  fromUserId: 'me',
  fromUserName: '我',
  toUserId: 'peer-1',
  content: '兑换卡',
  type: 'text',
  createdAt: '2026-11-10T09:00:01.000Z',
  ...over,
})

describe('mergeLatestMessages：同一行不得重复插入', () => {
  it('id 相同（后端回传 messageId 的主路径）→ 不重复、不新增', () => {
    const sent = localMsg({ id: 'msg-server-1' })
    const r = mergeLatestMessages([sent], [dbRow()])
    expect(r.messages).toHaveLength(1)
    expect(r.added).toBe(0)
    expect(r.upgraded).toBe(0)
  })

  it('本地随机 id + 数据库行（历史缺陷场景）→ 就地升级，仍只有一条', () => {
    const optimistic = localMsg({ _local: true })
    const r = mergeLatestMessages([optimistic], [dbRow()])
    expect(r.messages, '同一句话不得回显两条').toHaveLength(1)
    expect(r.messages[0].id, '应换成数据库权威 id').toBe('msg-server-1')
    expect(r.messages[0]._local, '升级后必须去掉占位标记').toBeUndefined()
    expect(r.added).toBe(0)
    expect(r.upgraded).toBe(1)
  })

  it('时间窗外的同内容消息不误合并（可能真的是另一条）', () => {
    const old = localMsg({ _local: true, createdAt: '2026-11-10T08:00:00.000Z' })
    const r = mergeLatestMessages([old], [dbRow({ createdAt: '2026-11-10T09:00:01.000Z' })])
    expect(r.messages).toHaveLength(2)
    expect(r.added).toBe(1)
    expect(r.upgraded).toBe(0)
  })

  it('同一句话先后发两次 → 两条各自升级，不会被并成一条', () => {
    const first = localMsg({ id: 'local-a', _local: true, createdAt: '2026-11-10T09:00:00.000Z' })
    const second = localMsg({ id: 'local-b', _local: true, createdAt: '2026-11-10T09:00:30.000Z' })
    const rows = [
      dbRow({ id: 'msg-a', createdAt: '2026-11-10T09:00:01.000Z' }),
      dbRow({ id: 'msg-b', createdAt: '2026-11-10T09:00:31.000Z' }),
    ]
    const r = mergeLatestMessages([first, second], rows)
    expect(r.messages).toHaveLength(2)
    expect(r.messages.map(m => m.id)).toEqual(['msg-a', 'msg-b'])
    expect(r.upgraded).toBe(2)
    expect(r.added).toBe(0)
  })

  it('对端发来的新消息正常追加', () => {
    const incoming = dbRow({ id: 'msg-in', fromUserId: 'peer-1', content: '好的' })
    const r = mergeLatestMessages([localMsg()], [incoming])
    expect(r.messages).toHaveLength(2)
    expect(r.added).toBe(1)
  })

  it('无 id 的行忽略（无法去重，宁可丢弃也不制造重复）', () => {
    const r = mergeLatestMessages([], [{ ...dbRow(), id: undefined }])
    expect(r.messages).toHaveLength(0)
    expect(r.added).toBe(0)
  })

  it('重复调用保持幂等（每 4s 轮询不应累积）', () => {
    let list = [localMsg({ _local: true })]
    for (let i = 0; i < 3; i++) {
      list = mergeLatestMessages(list, [dbRow()]).messages
    }
    expect(list).toHaveLength(1)
    expect(list[0].id).toBe('msg-server-1')
  })
})
