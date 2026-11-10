/**
 * 局域网聊天气泡列表的增量合并（纯函数，便于单测）。
 *
 * 背景（2026-11-10 实际缺陷）：发送消息后气泡**回显两条**，关掉对话框重开则正常。
 *   原因：发送成功后在本地插一条乐观消息，但历史实现拿不到服务端 messageId
 *   （后端 `send_message` 只返回 bool），前端只好自己 `crypto.randomUUID()`；
 *   而落库用的是后端生成的 `msg-<uuid>`。两个 id 对不上，对话框打开期间的
 *   兜底增量刷新（每 4s 从 SQLite 拉最新一页、按 id 去重）就把同一行当成新消息
 *   又插了一条 —— 于是同一句话出现两次；重开对话框只从库里读，所以只有一条。
 *
 * 该文件同时兜住两类残余情况：
 *   1. 后端/旧版本未回传 messageId → 乐观消息带 `_local: true`，合并时就地「升级」成
 *      数据库行（换成权威 id、去掉 `_local`），**不新增气泡**；
 *   2. 同一句话在不同时间真的发了两次 → 每条乐观消息各自匹配最近的一行数据库记录，
 *      不会被误合并成一条（靠时间窗 + 已匹配集合约束）。
 */

export interface LanChatMessage {
  id?: string
  fromUserId?: string
  fromUserName?: string
  toUserId?: string
  toUserName?: string
  content?: string
  type?: string
  createdAt?: string
  /** 本地乐观插入、尚未拿到服务端 id 的占位消息标记 */
  _local?: boolean
  [key: string]: unknown
}

export interface MergeResult {
  messages: LanChatMessage[]
  /** 真正新增的气泡数（升级占位消息不算） */
  added: number
  /** 就地升级的占位消息数 */
  upgraded: number
}

/** 判定"同一条消息"的弱键：方向 + 类型 + 正文 */
function sameMessageKey(m: LanChatMessage): string {
  return `${m.fromUserId || ''}|${m.type || ''}|${m.content || ''}`
}

function timeOf(m: LanChatMessage): number {
  if (!m.createdAt) {return Number.NaN}
  const t = new Date(m.createdAt).getTime()
  return Number.isFinite(t) ? t : Number.NaN
}

/**
 * 把「最新一页（数据库返回，DESC 反转后为 ASC）」合并进本地列表。
 *
 * 规则（按顺序）：
 *   - 无 id 的行直接忽略（无法去重）；
 *   - id 已存在 → 跳过（实时事件已经插过 / 分页加载过）；
 *   - 本地存在同键、时间窗内的 `_local` 占位消息 → 就地升级（保留原位置）；
 *   - 其余 → 追加到末尾。
 *
 * @param existing 当前本地列表（不会被修改）
 * @param rows     数据库最新一页（时间正序）
 * @param windowMs 占位消息与数据库行允许的时间差（默认 15s；网络/排队延迟足够覆盖）
 */
export function mergeLatestMessages(
  existing: LanChatMessage[],
  rows: LanChatMessage[],
  windowMs = 15000,
): MergeResult {
  const messages = existing.slice()
  const knownIds = new Set(messages.map(m => m.id).filter((id): id is string => !!id))
  const claimedLocal = new Set<number>()
  let added = 0
  let upgraded = 0

  for (const row of rows) {
    if (!row || !row.id || knownIds.has(row.id)) {continue}
    const key = sameMessageKey(row)
    const rowTime = timeOf(row)

    const idx = messages.findIndex((m, i) => {
      if (claimedLocal.has(i) || m._local !== true) {return false}
      if (sameMessageKey(m) !== key) {return false}
      const msgTime = timeOf(m)
      // 任一方时间不可解析时，退化为"同键即同一条"（宁升级不重复）
      if (!Number.isFinite(rowTime) || !Number.isFinite(msgTime)) {return true}
      return Math.abs(msgTime - rowTime) <= windowMs
    })

    if (idx !== -1) {
      claimedLocal.add(idx)
      const merged: LanChatMessage = {...messages[idx], ...row}
      delete merged._local
      messages.splice(idx, 1, merged)
      knownIds.add(row.id)
      upgraded++
      continue
    }

    messages.push(row)
    knownIds.add(row.id)
    added++
  }

  return {messages, added, upgraded}
}
