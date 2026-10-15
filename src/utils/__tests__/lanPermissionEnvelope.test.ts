import { describe, it, expect } from 'vitest'

/**
 * `lan_check_network_permission` 返回**双层信封**，前端必须解开。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 局域网协作面板显示：
 *
 *     网络权限检测异常
 *     UDP broadcast test failed
 *
 * 但同一面板里**局域网用户列表工作正常**（发现 2 台设备、
 * 显示主机名/IP/版本、还在"自动重连中"）—— 提示与实际能力矛盾。
 *
 * 实测该命令的真实返回：
 *
 *     {"success":true,"data":{"success":true,"data":{"granted":true}}}
 *
 * 而 `core::commands_lan::lan_check_network_permission` 返回的是
 * `{success:true, data:{granted}}`（内层信封），Web 层再包一层 →
 * **两层**。前端只解一层时 `res.data.granted` 恒为 `undefined`
 * → `granted !== true` → **权限正常也判失败**。
 *
 * 后果有两层：
 *   ① 误报"检测异常"（实际权限正常）；
 *   ② 把后端英文原文 `UDP broadcast test failed` 透给中文用户。
 *
 * 与本会话修过的 `sftp_get_downloads_dir` / `find_log_matches` /
 * `lan_get_peer_remarks` 属同一类缺陷。
 */

const MODS = import.meta.glob('../tauri-api.ts', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(MODS)[0]

/** 与 tauri-api 同源的解包逻辑 */
/**
 * 复刻 tauri-api 的读取路径。
 *
 * 真实链路是**三层**：
 *   ① `tauriInvoke` 的返回值 = Web dispatch 的信封 `{success, data:<core 的返回>}`
 *   ② core 的返回         = `{success, data:{granted, error?, kind?}}`
 *   ③ 所以 `res.data` 拿到的是**第 ② 层的信封**，还要再取一次 `.data`
 *
 * 原实现只做 ①，`res.data.granted` 恒 undefined → 权限正常也判失败。
 */
function unwrap(res: any) {
  const outer = res?.data
  const data = (outer && typeof outer === 'object' && outer.data && typeof outer.data === 'object')
    ? outer.data
    : outer
  const granted = data?.granted === true
  return {
    success: granted,
    error: granted ? undefined : (data?.error ?? 'UDP broadcast test failed'),
    kind: data?.kind,
  }
}

describe('lan_check_network_permission 双层信封', () => {
  it('双层（真实形状）能正确解出 granted', () => {
    const r = unwrap({ success: true, data: { success: true, data: { granted: true } } })
    expect(r.success, 'granted=true 时不得判为失败').toBe(true)
    expect(r.error).toBeUndefined()
  })

  it('双层 + 被拒：解出 kind 与 error', () => {
    const r = unwrap({
      success: true,
      data: { success: true, data: { granted: false, error: 'Operation not permitted', kind: 'tcc_blocked' } },
    })
    expect(r.success).toBe(false)
    expect(r.kind).toBe('tcc_blocked')
    expect(r.error).toContain('Operation not permitted')
  })

  /** ★ 反向：单层形状也要兼容（避免修双层时把单层改坏） */
  it('单层形状仍然兼容', () => {
    expect(unwrap({ success: true, data: { granted: true } }).success).toBe(true)
    expect(unwrap({ data: { granted: false, error: 'x' } }).success).toBe(false)
  })

  it('缺字段时不炸，按失败处理并给出兜底文案', () => {
    const r = unwrap({ success: true, data: { success: true, data: {} } })
    expect(r.success).toBe(false)
    expect(r.error).toBe('UDP broadcast test failed')
  })

  it('源码里有共享的双层解包函数，且被本案三个命令使用', () => {
    expect(src, '读不到 tauri-api.ts').toBeTruthy()
    const s2 = src!
    // ① 共享函数存在（抽出来后为模块顶层 function）
    const fnIdx = s2.indexOf('function unwrapLanPayload')
    expect(fnIdx, '应有共享的 unwrapLanPayload（唯一实现，第 19 条）').toBeGreaterThan(-1)
    const fnBody = s2.slice(fnIdx, fnIdx + 600)
    expect(
      /\.data\b/.test(fnBody) && /return/.test(fnBody),
      'unwrapLanPayload 必须真的做"再下钻一层"的判断',
    ).toBe(true)

    // ② 本案命令必须调用它，而不是各自内联一遍
    //
    // ⚠️ 必须按**函数边界**截取，不能用固定长度窗口：
    //   第一版用 `i2 + 1200`，而 `lanGetAllUnreadCounts` 体长仅 809 字符 —
    //   窗口跨到了下一个函数（那里也有 unwrapLanPayload），
    //   于是"还原成直接取 res.data"的探针**仍被判通过**（假阴性）。
    const bodyOf = (name: string) => {
      const i2 = s2.indexOf(`${name}: async`)
      expect(i2, `未找到 ${name} 的实现`).toBeGreaterThan(-1)
      // 下一个同级方法（4 空格缩进 + `名字: async`）即边界
      const rest = s2.slice(i2 + 1)
      const nxt = rest.search(/\n    [A-Za-z_][A-Za-z0-9_]*: (?:async )?/)
      return s2.slice(i2, nxt < 0 ? s2.length : i2 + 1 + nxt)
    }
    /** 去掉行注释与块注释正文，避免断言命中**解释性注释**（本会话第 6 次同类） */
    const stripComments = (t: string) =>
      t.split('\n')
        .filter((l) => !l.trim().startsWith('//') && !l.trim().startsWith('*') && !l.trim().startsWith('/*'))
        .join('\n')

    for (const name of ['lanGetAllUnreadCounts', 'lanGetUnreadCount', 'lanCheckNetworkPermission', 'lanGetPermissionStatus']) {
      const body = bodyOf(name)
      // ⚠️ 必须剥注释后判：探针实测发现，把实现还原成 `res.data` 后，
      //   函数体里**注释**仍含 `unwrapLanPayload` 一词 → 断言假通过。
      const code = stripComments(body)
      expect(
        code.includes('unwrapLanPayload'),
        `${name} 必须用共享的 unwrapLanPayload —— ` +
          '只解一层会把内层信封当载荷（实测：权限正常也报"检测异常"、' +
          '未读计数把 "success"/"data" 当 peerId）。',
      ).toBe(true)
      // ③ 不得再直接读 res.data.granted / 直接把 res.data 当载荷
      const codeOnly = code
      expect(/res\.data\.granted/.test(codeOnly), `${name} 不得直接读 res.data.granted`).toBe(false)
    }
  })
})


/**
 * `lan_send_message` 的双层信封 —— **发送失败被当成成功**。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 对不存在的 peer 发消息，真实返回：
 *
 *     {success:true, data:{success:false, error:"Peer not found"}}
 *
 * （outer 是 dispatch 信封，**真正的成败在内层**。）
 *
 * `lanSendMessage` 原实现：
 *
 *     return { success: !!res.success, sent: res.data?.sent, error: res.error }
 *
 * 三个全错：outer.success 恒 true；`res.data.sent` 恒 undefined（sent 在
 * `data.data` 里）；`res.error` 恒 undefined（真错在内层）。
 *
 * 消费方 `ChatPanel.vue` 的逻辑是 `result.success ? 加入UI : 报错` ——
 * 于是**发送失败的消息被照常加进 UI**，用户以为已送达，
 * 对方永远收不到，且没有任何错误提示。
 *
 * （顺带核实：ChatPanel 读的 `queued`/`messageId`/`incompatibleVersion`
 *  在 core 的发送响应里**根本不存在** —— `messageId` 只出现在
 *  接收事件 `lan-message-received` 里。那些分支是死代码。）
 */
describe('lan_send_message 双层信封', () => {
  it('源码里 lanSendMessage 用了共享解包，且 success 综合内外两层', () => {
    expect(src, '读不到 tauri-api.ts').toBeTruthy()
    const s2 = src!
    const i2 = s2.indexOf('lanSendMessage: async')
    expect(i2, '未找到 lanSendMessage').toBeGreaterThan(-1)
    const rest = s2.slice(i2 + 1)
    const nxt = rest.search(/\n    [A-Za-z_][A-Za-z0-9_]*: (?:async )?/)
    const body = s2.slice(i2, nxt < 0 ? s2.length : i2 + 1 + nxt)
    const code = body.split('\n').filter((l) => !l.trim().startsWith('//')).join('\n')
    expect(
      code.includes('unwrapLanPayload'),
      'lanSendMessage 必须用共享解包 —— 原实现把 outer.success 当真实成败，' +
        '发送失败（Peer not found）也返回 success:true。',
    ).toBe(true)
    expect(
      code.includes("?.sent === true") || /sent === true/.test(code),
      'sent 必须从解包后的内层读取并严格 === true（不能沿用 undefined）',
    ).toBe(true)
    expect(
      code.includes('data as any)?.error') || code.includes('(data as any)?.error'),
      '内层 error 必须透传 —— 否则发送失败无任何提示',
    ).toBe(true)
  })

  /** 复刻修复后的语义 */
  const interpret = (res: any) => {
    const outer = res?.data
    const data = (outer && typeof outer === 'object' && outer.data && typeof outer.data === 'object')
      ? outer.data
      : outer
    const ok = !!res?.success && data?.success !== false && data?.sent === true
    return { success: ok, sent: ok, error: ok ? undefined : (data?.error || res?.error || '消息发送失败') }
  }

  it('失败（Peer not found）不再被当成成功', () => {
    const r = interpret({ success: true, data: { success: false, error: 'Peer not found' } })
    expect(r.success, '发送失败不得报成功').toBe(false)
    expect(r.error).toBe('Peer not found')
  })

  it('成功路径 sent=true', () => {
    const r = interpret({ success: true, data: { success: true, data: { sent: true } } })
    expect(r.success).toBe(true)
    expect(r.sent).toBe(true)
    expect(r.error).toBeUndefined()
  })
})


/**
 * 其余 `lan_*` 消费方也必须在**解包后**读取载荷。
 *
 * ## 回归背景（2026-10-16）
 *
 * 修完 `lan_send_message` 后做了**系统扫描**：找出所有"调用了已知双层命令、
 * 却只看 outer 层"的前端函数，共 15 个。其中消费方**真的接收返回值**的有 3 个：
 *
 *     lanUploadAvatar      return res.data           → 调用方读 .path 得 undefined
 *     lanGetAvatarPath     return res.data           → .path 与 .isEmoji 都是 undefined
 *     lanScreenshot        res.data ?? {}            → 同上
 *
 * 实测 `lan_get_avatar_path`：
 *
 *     {"success":true,"data":{"success":true,"data":{"isEmoji":true,"path":"/tmp/some.png"}}}
 *     消费方读 res.data.path  → undefined
 *     消费方读 res.data.isEmoji → undefined
 *
 * 注意 `lanGetAvatarPath` 原实现有兜底 `return { isEmoji: true, path: avatar }`，
 * 但兜底条件是 `!(res.success && res.data)` —— 内层信封**非空**，
 * 所以兜底**不触发**，连"降级显示原值"都做不到。
 */
describe('其余 lan_* 消费方的解包', () => {
  const bodyOf = (name: string) => {
    const s2 = src!
    const i2 = s2.indexOf(`${name}: async`)
    expect(i2, `未找到 ${name}`).toBeGreaterThan(-1)
    const rest = s2.slice(i2 + 1)
    const nxt = rest.search(/\n    [A-Za-z_][A-Za-z0-9_]*: (?:async )?/)
    const body = s2.slice(i2, nxt < 0 ? s2.length : i2 + 1 + nxt)
    // 剥注释，避免命中解释性注释（本会话第 6 次同类）
    return body.split('\n').filter((l) => !l.trim().startsWith('//') && !l.trim().startsWith('*')).join('\n')
  }

  for (const name of ['lanUploadAvatar', 'lanGetAvatarPath', 'lanScreenshot']) {
    it(`${name} 必须用共享解包读取载荷`, () => {
      const code = bodyOf(name)
      expect(
        code.includes('unwrapLanPayload'),
        `${name} 必须解包双层信封 —— 否则返回的是内层信封，` +
          '调用方读 .path/.isEmoji 等字段恒为 undefined。',
      ).toBe(true)
      expect(
        /return res\.data\b/.test(code),
        `${name} 不得直接 return res.data（那是内层信封）`,
      ).toBe(false)
    })
  }
})
