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
