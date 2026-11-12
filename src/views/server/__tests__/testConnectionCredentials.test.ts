import { describe, it, expect } from 'vitest'

/**
 * GUI「测试连接」必须把 serverId 传给后端（2026-11-12 实测故障）。
 *
 * 故障现象：编辑既有服务器 → 密码框为空（提示「留空则保留原密码」）→ 点「测试连接」
 * 报 `连接失败: 没有可用的认证方式`；而终端 / SFTP 都能连上。
 *
 * 根因：桌面端 `tauri-api.testConnection` 只发 host/port/username/空密码，
 * **从不发 serverId**。后端 `ssh_test_connection` 仅在「有 serverId 且未提供凭据」时
 * 才按 id 从库里解密凭据（推荐路径）；没有 id 就退化成"手工配置"，空密码
 * + 空密钥 → 没有可用认证方式。CLI 与 Web 分发层早已支持 serverId，只有桌面端漏了。
 *
 * 本测试是源码级断言（`testConnection` 是 `getTauriAPI()` 闭包里的方法，
 * 组件级单测要 mock 整个 IPC 层，成本高且易与实现脱节；这里锁住"必须带 serverId"
 * 这一契约）。读源码用 `import.meta.glob('?raw')`，**不能用 node:fs**（tsconfig 无 node 类型）。
 */

function pick(mods: Record<string, string>, label: string): string {
  const src = Object.values(mods)[0]
  if (!src) {
    throw new Error(`读不到源码：${label}（glob 路径写错？）`)
  }
  return src
}

const TAURI_API = pick(
  import.meta.glob('../../../utils/tauri-api.ts', { query: '?raw', import: 'default', eager: true }) as Record<string, string>,
  'utils/tauri-api.ts'
)

/** 截取 `方法名:` 到下一个同级方法定义之前的源码片段 */
function methodBlock(src: string, method: string): string {
  const start = src.indexOf(`${method}: async`)
  if (start === -1) {return ''}
  const rest = src.slice(start + method.length + 1)
  const end = rest.indexOf('\n    },')
  return end === -1 ? rest.slice(0, 800) : rest.slice(0, end)
}

describe('GUI 测试连接：必须以 serverId 让后端取库中凭据', () => {
  it('testConnection 请求体包含 serverId（去掉注释后断言，避免注释让它假绿）', () => {
    const body = methodBlock(TAURI_API, 'testConnection').replace(/\/\/.*$/gm, '')
    expect(body, '找不到 testConnection 实现').toBeTruthy()
    expect(
      body,
      'testConnection 必须传 serverId —— 否则编辑服务器（密码框留空）时测试连接必然报「没有可用的认证方式」'
    ).toContain('serverId')
  })

  it('serverId 取自入参 server.id（而不是硬编码/空值）', () => {
    const body = methodBlock(TAURI_API, 'testConnection')
    expect(body).toMatch(/serverId:\s*server\.id/)
  })

  it('仍保留表单凭据字段（新建服务器时没有 id，需要靠表单密码）', () => {
    const body = methodBlock(TAURI_API, 'testConnection')
    for (const field of ['password', 'sshKeyPath', 'authType', 'host', 'username']) {
      expect(body, `新建服务器测试连接必须能用到表单字段 ${field}`).toContain(field)
    }
  })
})
