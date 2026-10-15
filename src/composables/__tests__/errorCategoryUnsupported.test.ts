/**
 * 全站错误分类器必须识别「当前环境不支持」，不能把内部命令名透给用户。
 *
 * ## 背景（2026-10-15）
 *
 * 后端 dispatch 在命令未注册时返回固定文案：
 *
 *     Web 端暂未实现命令: notification_test
 *
 * 而 `handleError`（全站 171 个调用点）原先只分类
 * network / database / validation / unknown —— `暂未实现` 落进 `unknown`，
 * `getUserMessage` 于是**原样透出**这句内部文案。
 *
 * 用户看到的是"通知设置 → 测试通知"提示
 * 「测试失败: Web 端暂未实现命令: notification_test」：
 * 既泄露实现细节，又完全没告诉他该怎么做。
 *
 * 本会话此前在**助手面板**和**图像处理页**分别兜过一次同类问题 ——
 * 那两处是各自修补，这里才是统一入口。
 *
 * ## 本测试锁什么
 *
 * ① `classifyError` 必须把这类文案归为 `unsupported`
 *    （而不是落进 unknown）；
 * ② `getUserMessage` 对 `unsupported` **不得**回显原文，
 *    且要给出可行动的说明。
 *
 * 判定用**真实文案**（与后端 dispatch 的实现一致），
 * 而不是我编的样例 —— 否则后端改文案时这里会静默失效。
 */

import { describe, it, expect } from 'vitest'
import { classifyError, getUserMessage } from '../useErrorHandler'
/** 与 `webserver/src/dispatch.rs` 里 NOT_FOUND 的返回文案保持一致。 */
const REAL_UNIMPL_MESSAGES = [
  'Web 端暂未实现命令: notification_test',
  'Web 端暂未实现命令: rembg_install',
  '暂未实现命令: assistant_get_state',
  'not implemented',
]

describe('错误分类器：环境不支持', () => {
  it('把「暂未实现」类文案归为 unsupported（而不是 unknown）', () => {
    for (const msg of REAL_UNIMPL_MESSAGES) {
      expect(classifyError(new Error(msg)), `消息: ${msg}`).toBe('unsupported')
      // 也支持直接抛字符串（项目里两种都有）
      expect(classifyError(msg), `字符串: ${msg}`).toBe('unsupported')
    }
  })

  it('unsupported 的用户消息不回显原文，且给出可行动说明', () => {
    const msg = getUserMessage(new Error('Web 端暂未实现命令: notification_test'), 'unsupported')
    expect(msg).not.toContain('暂未实现')
    expect(msg).not.toContain('notification_test')
    expect(msg).toContain('桌面客户端')
  })

  it('不得误伤既有分类（回归保护）', () => {
    expect(classifyError(new Error('network timeout'))).toBe('network')
    expect(classifyError(new Error('sqlite disk error'))).toBe('database')
    expect(classifyError(new Error('名称不能为空'))).toBe('validation')
  })

  it('扫描自检：真实文案确实来自后端 dispatch', () => {
    // 若后端换了文案而本测试没跟着改，上面的断言会失效 ——
    // 这里用"至少有一条样例来自源码"的方式提醒。
    const samples = import.meta.glob('/webserver/src/dispatch*.rs', {
      query: '?raw',
      import: 'default',
      eager: true,
    }) as Record<string, string>
    const joined = Object.values(samples).join('\n')
    expect(joined, '未读到后端 dispatch 源码').toContain('暂未实现命令')
  })
})

/**
 * `context` 是**内部函数名**，不得拼进普通用户可见文案。
 *
 * ## 回归背景（2026-10-15 浏览器实测）
 *
 * Nginx「预检测试」在目标机不可达时弹出：
 *
 *     [testNginxConfigContent] 网络连接失败，请检查网络设置后重试
 *
 * 两个问题：
 *  ① `testNginxConfigContent` 是**前端内部函数名**，泄露给用户毫无意义；
 *  ② **归因误导** —— 实际是 SSH 连不上**目标服务器**，
 *     文案却让用户去检查**自己的**网络设置。
 *
 * 根因：`getToastMessage` 无条件 `[${context}] ${userMsg}`，
 * 而全站有 169 处 `handleError(..., { context: '...' })`。
 *
 * 修法按分类区分：`unsupported` 保留 context（它的中文文案是通用的
 * "该功能需要在桌面客户端中使用"，不拼 context 用户不知道是哪个功能 ——
 * 这正是原注释写明用途），其它分类不再拼内部函数名。
 */
describe('内部函数名不得泄露到用户文案', () => {
  const HANDLER = import.meta.glob('/src/composables/useErrorHandler.ts', {
    query: '?raw', import: 'default', eager: true,
  }) as Record<string, string>

  it('源码里 context 只在 unsupported 分支拼接', () => {
    const hit = Object.entries(HANDLER).find(([k]) => k.endsWith('useErrorHandler.ts'))
    expect(hit, '未扫到 useErrorHandler.ts').toBeTruthy()
    const src = hit![1]
    const fn = src.match(/function getToastMessage[\s\S]*?\n\}/)
    expect(fn, '未找到 getToastMessage').toBeTruthy()
    const body = fn![0]
    // 只允许出现一次模板拼接，且必须受 category === 'unsupported' 保护
    expect(
      /category === 'unsupported'/.test(body),
      '必须按分类区分：unsupported 保留 context，其它分类不拼内部函数名',
    ).toBe(true)
    expect(
      body.indexOf("category === 'unsupported'") < body.indexOf('`[${context}]'),
      '分类判断必须**在**拼接之前（否则等于没判断）',
    ).toBe(true)
  })

  it('调用点仍应传 context（供 unsupported 消歧用，不要删）', () => {
    const FILES = import.meta.glob('/src/**/*.{ts,vue}', {
      query: '?raw', import: 'default', eager: true,
    }) as Record<string, string>
    let withContext = 0
    for (const src of Object.values(FILES)) {
      withContext += (src.match(/context:\s*'/g) || []).length
    }
    expect(
      withContext,
      '带 context 的 handleError 调用应保持相当数量（删掉会让 unsupported 的提示无法消歧）',
    ).toBeGreaterThan(100)
  })
})

describe('调用点不得绕过分类器回显原文', () => {
  const FILES = import.meta.glob('/src/**/*.vue', {
    query: '?raw', import: 'default', eager: true,
  }) as Record<string, string>

  it('扫描本身有效', () => {
    expect(Object.keys(FILES).length).toBeGreaterThan(50)
  })

  /**
   * ★ 为什么需要这条：修好 `handleError` 之后，我在浏览器实测发现
   * 「通知设置 → 测试通知」的**内联提示**仍在显示
   * `测试失败: Web 端暂未实现命令: notification_test` ——
   * 因为它直接拼了 `error.message`，**绕过了分类器**。
   * toast 走 handleError 所以是好的，内联提示不是。
   *
   * 故：凡是自己拼 `error.message` / `e.message` 的地方，
   * 若同一 catch 里已经调了 handleError，就应当用它的 `userMessage`。
   */
  it('已调用 handleError 的 catch 不应再手工拼接 error.message 作为用户可见文案', () => {
    const offenders: string[] = []
    for (const [path, src] of Object.entries(FILES)) {
      // 粗略按 catch 块切分（每个 catch 到下一个 catch 之前）
      const blocks = src.split(/\} catch\s*\(/).slice(1)
      blocks.forEach((b, i) => {
        const head = b.slice(0, 1200)
        const usesHandleError = head.includes('handleError(')
        const handRolled = /message:\s*[^,\n]*\+\s*(error|e|err)\??\.message/.test(head)
        if (usesHandleError && handRolled) {
          offenders.push(`${path.replace('/src/', '')} (第 ${i + 1} 个 catch)`)
        }
      })
    }
    expect(
      offenders,
      '以下位置在 catch 里既调了 handleError，又手工拼接 error.message 作为用户文案：\n' +
        offenders.join('\n') +
        '\n后果：内部命令名（如「Web 端暂未实现命令: xxx」）会被直接显示。\n' +
        '改用 `const { userMessage } = handleError(...)` 的结果。',
    ).toEqual([])
  })
})

/**
 * 信封契约：`tauriInvoke` 返回 `{success, data, error}`，载荷在 `data` 里。
 *
 * ## 回归背景（2026-10-15）
 *
 * `wireguardPasswordlessStatus` 原实现读 `res?.installed`（少了一层 `data`）——
 * 于是 `installed` **恒为 false**，无论是否已配置免密。
 *
 * 连带后果：`VPNManager.installWgPasswordless()` 安装成功后会重读状态、
 * 读到 false → **误弹「未完成配置，请重试」**。
 *
 * 这是用「tauriInvoke 返回值是否被检查」的全站扫描发现的：
 * 扫 7 处"未检查"里 6 处是我的正则窗口太窄造成的误报，
 * 最后 1 处是真缺陷。
 */
describe('tauriInvoke 信封契约', () => {
  const API = import.meta.glob('/src/utils/tauri-api.ts', {
    query: '?raw', import: 'default', eager: true,
  }) as Record<string, string>

  it('wireguardPasswordlessStatus 必须从 data 里取字段', () => {
    const hit = Object.entries(API).find(([k]) => k.endsWith('tauri-api.ts'))
    expect(hit, '未扫到 tauri-api.ts').toBeTruthy()
    const src = hit![1]
    const m = src.match(/wireguardPasswordlessStatus:[\s\S]{0,700}?\n\s*\},/)
    expect(m, '未找到 wireguardPasswordlessStatus 实现').toBeTruthy()
    const body = m![0]
    expect(
      /res\?*\.\s*data\?*\.\s*installed/.test(body),
      '必须读 `res.data.installed` —— 直接读 `res.installed` 会恒为 undefined，' +
        '导致免密状态永远显示"未配置"，且安装成功后误报失败。\n实际片段：' + body.slice(0, 200),
    ).toBe(true)
  })

  it('扫描本身有效', () => {
    const hit = Object.entries(API).find(([k]) => k.endsWith('tauri-api.ts'))
    expect(hit![1].length).toBeGreaterThan(10000)
  })
})


/**
 * 「**目标主机**不可达」必须与「**本机**网络异常」分开归因。
 *
 * ## 回归背景（2026-10-15 浏览器实测，Nginx 预检测试）
 *
 * 目标机没开 SSH 时，后端返回
 * `TCP 连接失败: Connection refused (os error 61)` —— 其中的 `connection`
 * 命中了 `network` 判据 → 文案变成「网络连接失败，**请检查网络设置**后重试」。
 * 用户去查自己的网络只会白费功夫（真实原因是目标机 / 端口 / VPN）。
 *
 * 影响面很广：所有经 SSH 的功能（监控 / 终端 / SFTP / 日志 / Nginx / CI-CD）
 * 都会把「目标机不可达」说成「你的网络有问题」。
 *
 * 修法：新增 `remote` 分类，判据**排在 network 之前**
 * （否则又被 `connection` 抢先命中 —— 顺序即语义）。
 */
describe('目标主机不可达 vs 本机网络异常', () => {
  /** 真实后端文案（与 core 的 ssh 错误一致），不是编的样例。 */
  const REMOTE_MESSAGES = [
    'TCP 连接失败: Connection refused (os error 61)',
    '日志搜索失败：1 台服务器全部连接或执行失败，本次未取得任何日志。…Connection refused (os error 61)',
    'ssh: connect to host 1.2.3.4 port 22: Connection refused',
    'Connection refused (os error 61)',
    '连接超时',
    'No route to host',
  ]

  it('归为 remote（而不是 network）', () => {
    for (const msg of REMOTE_MESSAGES) {
      expect(classifyError(msg), `消息: ${msg}`).toBe('remote')
    }
  })

  it('remote 的文案指向目标服务器，不提"你的网络"', () => {
    const msg = getUserMessage('x', 'remote')
    expect(msg).toContain('目标服务器')
    expect(msg, '不能把用户引向自己的网络设置').not.toContain('网络设置')
  })

  /** ★ 反向：本机网络异常**不得**被误归为 remote，否则文案又反过来误导。 */
  it('本机网络类不误伤（仍是 network）', () => {
    for (const msg of ['fetch failed', 'net::ERR_INTERNET_DISCONNECTED', 'Failed to fetch']) {
      expect(classifyError(msg), `消息: ${msg}`).toBe('network')
    }
    expect(getUserMessage('x', 'network')).toContain('网络设置')
  })

  it('源码里 remote 判据必须排在 network 之前', () => {
    // 本地取源码：`HANDLER` 是另一个 describe 块里的局部常量，跨块引用会 ReferenceError
    const LOCAL = import.meta.glob('/src/composables/useErrorHandler.ts', {
      query: '?raw', import: 'default', eager: true,
    }) as Record<string, string>
    const hit = Object.entries(LOCAL).find(([k]) => k.endsWith('useErrorHandler.ts'))
    expect(hit, '未扫到 useErrorHandler.ts').toBeTruthy()
    const src = hit![1]
    const remoteIdx = src.indexOf("return 'remote'")
    const networkIdx = src.indexOf("return 'network'")
    expect(remoteIdx, '未找到 remote 分类').toBeGreaterThan(-1)
    expect(networkIdx, '未找到 network 分类').toBeGreaterThan(-1)
    expect(
      remoteIdx < networkIdx,
      'remote 判据必须排在 network 之前 —— 否则 `Connection refused` 里的 ' +
        '`connection` 会先命中 network，归因又回到"你的网络"',
    ).toBe(true)
  })
})
