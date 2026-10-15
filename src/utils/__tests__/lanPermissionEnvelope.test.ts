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

  it('源码里确实做了双层兼容（且不是死代码）', () => {
    expect(src, '读不到 tauri-api.ts').toBeTruthy()
    const s2 = src!
    // ⚠️ 必须从**实现**处开始截，不能从类型声明处
    //   （`tauri-api.ts` 里 `lanCheckNetworkPermission` 先出现在 interface 里，
    //    从那里 slice 拿不到函数体 —— 我第一版就这么写，断言恒失败）。
    const i = s2.indexOf('lanCheckNetworkPermission: async')
    expect(i, '未找到 lanCheckNetworkPermission 的实现').toBeGreaterThan(-1)
    const body = s2.slice(i, i + 2200)

    // ① 必须出现"再取一层 .data"的写法
    expect(
      /const\s+outer\s*=\s*res\.data/.test(body),
      '应先取 res.data 存为 outer，再判断是否还要下钻一层',
    ).toBe(true)
    // ② 这个中间变量必须真的被用于取值（防"写了但没用"）
    expect(
      /outer\.data/.test(body),
      'outer.data 必须被实际使用 —— 否则等于没做兼容',
    ).toBe(true)
    // ③ granted 必须从**下钻后**的 data 读取，而不是直接 res.data.granted
    //
    // ⚠️ 先剥注释再判：我在源码里写了「原实现只解一层，res.data.granted 恒为
    //   undefined」这句**解释性注释**，其中就含 `res.data.granted` ——
    //   不剥注释会让断言命中自己的注释而恒失败（本会话第 6 次同类）。
    const codeOnly = body
      .split('\n')
      .filter((l) => !l.trim().startsWith('//'))
      .join('\n')
    expect(
      /res\.data\.granted/.test(codeOnly),
      '不得直接读 res.data.granted —— 那是双层信封的**外层**，' +
        'granted 恒为 undefined，权限正常也判失败。',
    ).toBe(false)
    expect(codeOnly.includes('outer.data'), 'outer.data 必须出现在代码里').toBe(true)
  })
})
