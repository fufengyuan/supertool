import { describe, it, expect } from 'vitest'

/**
 * 服务器表单必须校验必填项 —— 表单自己标了 `*` 却完全不校验。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 「添加服务器」表单里「服务器名称」标着 `*`，但**保存按钮既不禁用、
 * 也不校验**。实测把表单整个留空点保存：
 *
 *     弹窗关闭（看起来成功）
 *     列表多出一条：`未连接 :22`
 *     数据库：{ name: '', host: '', port: 22, username: '' }
 *
 * 用户得到一条**永远连不上、也无法辨认**的服务器记录。
 *
 * 根因：`ServerForm.vue` 只是 `$emit('save')`（无 validate、无 :disabled），
 * `saveServer()` 直接构造对象发出去，后端 `add_server` 也不校验。
 *
 * ## 判据

 * 这次是我放宽后的扫描器扫出来的（判据详见
 * `scripts/` 里同类工具的说明：**校验必须在写入之前**，
 * 只统计 catch 块里的 toast.error 会把"只有异常处理"误判成已校验）。
 */

const FILES = import.meta.glob('../*.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.entries(FILES).find(([k]) => k.endsWith('/ServerManager.vue'))?.[1]

function bodyOf(name: string): string {
  const s = src!
  const i = s.indexOf(`async function ${name}(`)
  expect(i, `未找到 ${name}`).toBeGreaterThan(-1)
  const rest = s.slice(i + 1)
  const nxt = rest.search(/\n(?:async )?function /)
  const body = s.slice(i, nxt < 0 ? s.length : i + 1 + nxt)
  return body
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

/** 取写入调用（api.xxx / tauriCall）的位置，用于断言"校验在前" */
function firstWriteIndex(code: string): number {
  const m = /\bawait\s+[\w.$]*\.\w+\(|tauri(?:Call|Invoke)\s*\(/.exec(code)
  return m ? m.index : Infinity
}

describe('服务器表单必填校验', () => {
  it('读到 ServerManager.vue', () => {
    expect(src, '读不到 ServerManager.vue').toBeTruthy()
  })

  /** ★ 三项必填 + 端口范围，全部在写入之前 */
  it('saveServer 校验 name / host / username / port 且在发请求之前', () => {
    const code = bodyOf('saveServer')

    for (const label of ['请填写服务器名称', '请填写主机地址', '请填写用户名', '端口需为']) {
      expect(code.includes(label), `saveServer 缺少校验：${label}`).toBe(true)
    }

    const guardAt = Math.min(
      ...['请填写服务器名称', '请填写主机地址', '请填写用户名', '端口需为'].map((x) => code.indexOf(x)),
    )
    const writeAt = firstWriteIndex(code)
    expect(
      guardAt < writeAt,
      '校验必须早于任何写入调用 —— 后端 add_server 不校验，发出去就落库了。',
    ).toBe(true)
  })

  /** 提交的是 trim 后的值（防"看起来填了其实是空格"） */
  it('保存的是 trim 后的值', () => {
    const code = bodyOf('saveServer')
    expect(/const name = \(serverForm\.value\.name \?\? ''\)\.trim\(\)/.test(code), 'name 应 trim').toBe(true)
    expect(/const host = \(serverForm\.value\.host \?\? ''\)\.trim\(\)/.test(code), 'host 应 trim').toBe(true)
    expect(/const username = \(serverForm\.value\.username \?\? ''\)\.trim\(\)/.test(code), 'username 应 trim').toBe(true)

    // 提交对象里用的是这些变量，而非 serverForm 原值
    expect(/name,\s*\n\s*host,\s*\n\s*port,\s*\n\s*username,/.test(code),
      '提交给后端的应是 trim 后的 name/host/port/username').toBe(true)
    expect(/host: serverForm\.value\.host/.test(code), '不得再用未 trim 的 host').toBe(false)
    expect(/username: serverForm\.value\.username/.test(code), '不得再用未 trim 的 username').toBe(false)
  })
})
