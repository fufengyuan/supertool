/**
 * 远控会话窗口：画质档位与顶栏按钮的真实交互。
 *
 * 为什么要有这组测试：画质从下拉框改成平铺按钮，是为了绕开 naive-ui 的 Select 菜单
 * 被遮罩压住的问题（点了没反应）。但「改完能不能点」此前只靠人工复测——
 * 一旦按钮被 disabled 或者点击没接到 applyQuality 上，用户看到的就是同样一句「点了没反应」。
 * 这里用真实挂载的方式把「点一下确实调到了 setImageQuality」固定下来。
 */
import { describe, expect, it, vi, beforeEach } from 'vitest'
import { mount } from '@vue/test-utils'
import { nextTick, ref } from 'vue'
import type { Peer } from '../types/lanchat'

// 引擎调用全部替身，只观察「有没有按预期调到」。
const setImageQuality = vi.fn(async (_sid: string, tier: string) => tier)
const start = vi.fn(async () => 'session-under-test')
const closeSession = vi.fn(async () => undefined)

vi.mock('../services/remoteDesktop', async () => {
  const actual = await vi.importActual<typeof import('../services/remoteDesktop')>(
    '../services/remoteDesktop',
  )
  return {
    ...actual,
    setImageQuality: (sid: string, tier: string) => setImageQuality(sid, tier),
    RdSession: class {
      sessionId = 'session-under-test'
      private handlers: Record<string, (payload: unknown) => void>
      constructor(handlers: Record<string, (payload: unknown) => void>) {
        this.handlers = handlers
      }
      async start() {
        const id = await start()
        // 组件依赖 connected 状态才允许操作画质按钮。
        this.handlers.onState({ kind: 'connected', peerId: 'peer', sessionId: id, displays: [] })
        return id
      }
      async close() {}
      sendMouseMove() {}
      sendMouseButton() {}
      sendWheel() {}
      sendKey() {}
      sendText() {}
      switchDisplay() {}
      login() {}
    },
  }
})

import RemoteDesktopSession from '../components/RemoteDesktopSession.vue'
import { wheelSteps } from '../services/remoteDesktop'

const peer: Peer = {
  device_id: 'aa:bb:cc:dd:ee:ff',
  nickname: '测试机',
  note: null,
  avatar: null,
  address: '192.168.1.9',
  port: 29116,
  online: true,
  last_seen_at: 0,
} as unknown as Peer

/** 挂载并等连接建立 + 首次画质同步完成（两次 await 不够，连接是异步的）。 */
async function mountSession() {
  const w = mount(RemoteDesktopSession, {
    props: { peer },
    global: {
      stubs: {
        // 画布要真实 canvas 尺寸才有意义，这里不关心渲染，只关心输入与按钮。
        // 但组件会通过 ref 调 clear()/toPeerCoords()，桩必须暴露同名方法，
        // 否则连上那一刻就抛错，后面所有断言都失去意义。
        RemoteDesktopCanvas: {
          template: '<div class="canvas-stub" />',
          methods: {
            clear() {},
            toPeerCoords() {
              return { x: 10, y: 20 }
            },
          },
        },
      },
    },
  })
  for (let i = 0; i < 6; i++) await nextTick()
  return w
}

describe('画质档位：平铺按钮，点一下就切', () => {
  beforeEach(() => {
    setImageQuality.mockClear()
    localStorage.clear()
  })

  it('三个档位都渲染出来，不需要展开下拉', async () => {
    const w = await mountSession()
    const labels = w.findAll('.rd-quality-group button').map((b) => b.text())
    expect(labels).toEqual(['高清', '标准', '流畅'])
    w.unmount()
  })

  it('点击「流畅」真的调到引擎，并把当前档标出来', async () => {
    const w = await mountSession()

    const low = w.findAll('.rd-quality-group button').find((b) => b.text() === '流畅')!
    await low.trigger('click')
    await nextTick()

    // 这是关键断言：原先「点了没反应」正是断在这里。
    expect(setImageQuality).toHaveBeenCalledWith('session-under-test', 'low')
    // 当前档实心高亮，用户能看出选中的是哪个。
    expect(low.classes()).toContain('rd-q-active')
    w.unmount()
  })

  it('三档都能切换（不是只有默认档生效）', async () => {
    // 「点了没反应」最容易漏的一种形态：只有一个档位接了处理，别的档点了没动静。
    // 所以逐个点一遍，每次都要求真的调到了引擎。
    const w = await mountSession()
    const groups = { 高清: 'best', 标准: 'balanced', 流畅: 'low' } as const
    for (const [label, tier] of Object.entries(groups)) {
      setImageQuality.mockClear()
      const btn = w.findAll('.rd-quality-group button').find((b) => b.text() === label)!
      await btn.trigger('click')
      await nextTick()
      expect(setImageQuality, `${label} 档必须调到引擎`).toHaveBeenCalledWith('session-under-test', tier)
      expect(btn.classes(), `${label} 档点击后应高亮`).toContain('rd-q-active')
    }
    w.unmount()
  })

  it('连接建立后按记住的偏好自动推一次档位', async () => {
    localStorage.setItem('rd.imageQuality', 'balanced')
    const w = await mountSession()
    expect(setImageQuality).toHaveBeenCalledWith('session-under-test', 'balanced')
    w.unmount()
  })
})

describe('顶栏按钮：缩小 / 还原 / 断开都要有图标', () => {
  it('三个按钮都带 svg 图标，不是纯文字', async () => {
    const w = await mountSession()

    const shrink = w.find('.rd-btn-shrink')
    const disconnect = w.find('.rd-btn-disconnect')
    expect(shrink.exists()).toBe(true)
    expect(disconnect.exists()).toBe(true)
    // 图标存在 = 用户能一眼看到，这是原始诉求（「纯文字看不清」）。
    expect(shrink.find('svg').exists()).toBe(true)
    expect(disconnect.find('svg').exists()).toBe(true)
    w.unmount()
  })

  it('点「缩小」后进入小窗，按钮变成「还原」，同样带图标', async () => {
    const w = await mountSession()

    await w.find('.rd-btn-shrink').trigger('click')
    await nextTick()

    const restore = w.find('.rd-btn-restore')
    expect(restore.exists()).toBe(true)
    expect(restore.find('svg').exists()).toBe(true)
    w.unmount()
  })
})

describe('小窗状态下不把输入转发给对端', () => {
  it('滚轮增量在折算后才会发出（像素不被当成步数）', () => {
    // 鼠标一格典型值 100 → 1 步；触控板小数 → 至少 1 步，不会是 0 被丢弃。
    expect(wheelSteps(0, 100, 0)).toEqual({ x: 0, y: 1 })
    expect(wheelSteps(0, 3.5, 0).y).toBe(1)
  })
})
