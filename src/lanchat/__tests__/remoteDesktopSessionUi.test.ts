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
const sendWheel = vi.fn()
const sendKey = vi.fn()
const sendText = vi.fn()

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
      sendWheel(x: number, y: number) {
        sendWheel(x, y)
      }
      sendKey(name: string, down: boolean, press: boolean, mods: unknown) {
        sendKey(name, down, press, mods)
      }
      sendText(t: string) {
        sendText(t)
      }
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
  // attachTo: document.body 是必须的。
  //
  // 默认 mount 出来的组件是**游离**的（不在 document 里），而测试运行环境 jsdom
  // 的窗口事件分发规则是：事件只沿 document 树冒泡，离树节点派发的事件到不了 window。
  // 组件在真机上必然挂在 document 里，键盘转发的兜底逻辑（挂 window）才有意义；
  // 不 attachTo 就等于在测一个真实环境里不存在的场景，兜底逻辑永远测不到。
  const host = document.createElement('div')
  document.body.appendChild(host)
  const w = mount(RemoteDesktopSession, {
    props: { peer },
    attachTo: host,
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

/** 等一个宏任务：可打印字符的 keydown 发送被推迟到 setTimeout(0)（为让 compositionstart 抢断）。 */
async function flushMacros() {
  await new Promise((resolve) => setTimeout(resolve, 40))
  await nextTick()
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

describe('粘贴：下发一次 Cmd/Ctrl+V，而不是推本地文本', () => {
  beforeEach(() => {
    sendKey.mockClear()
  })

  it('按住 Cmd 再粘贴：转成对端的一次 VK_V（带 Cmd 修饰位）', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink')
    expect(sink.exists()).toBe(true)
    // 真实时序：先按修饰键，再按 V，浏览器才派发 paste。
    // 中间转发的 V 键由 mapKeyboardEvent 有意丢弃，所以这里只应该看到粘贴那一次。
    await sink.trigger('keydown', { code: 'MetaLeft', key: 'Meta', metaKey: true })
    await sink.trigger('paste', {
      clipboardData: { getData: () => '本机剪贴板中的文字' },
    })
    await nextTick()
    expect(sendKey).toHaveBeenCalledTimes(2)
    expect(sendKey.mock.calls[0][0]).toBe('VK_V')
    expect(sendKey.mock.calls[0][3]).toMatchObject({ command: true, ctrl: false })
    w.unmount()
  })

  it('没有任何修饰键信息时（右键菜单粘贴）退回平台默认', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink')
    await sink.trigger('paste', { clipboardData: { getData: () => 'x' } })
    await nextTick()
    // 不知道用户按了什么时按平台默认：本机是 mac → Cmd+V。
    // 这条断言同时锁住「不能把 command 和 ctrl 都置 true」——两个修饰位同时带
    // 会让对端收到一个双修饰组合键，落到系统快捷键上可能是别的动作。
    expect(sendKey).toHaveBeenCalledTimes(2)
    expect(sendKey.mock.calls[0][0]).toBe('VK_V')
    const mods = sendKey.mock.calls[0][3] as Record<string, boolean>
    expect(mods.command !== mods.ctrl).toBe(true)
    w.unmount()
  })
})

describe('滚轮：缩放模式转发给对端，1:1 模式留给本地平移', () => {
  beforeEach(() => {
    sendWheel.mockClear()
  })

  /** 造一个浏览器风格的滚轮事件（deltaMode 0 = 像素）。 */
  function wheelEvent(deltaY: number): WheelEvent {
    return {
      deltaX: 0,
      deltaY,
      deltaMode: 0,
      preventDefault: vi.fn(),
    } as unknown as WheelEvent
  }

  it('缩放模式下滚轮按协议步数发出去（向下滚 → 负值）', async () => {
    const w = await mountSession()
    await w.find('.rd-stage').trigger('wheel', { deltaY: 120, deltaMode: 0 })
    await nextTick()
    // 向下滚 120 像素 → 1 步，且方向按协议取负。
    expect(sendWheel).toHaveBeenCalledWith(0, -1)
    w.unmount()
  })

  it('1:1 模式下滚轮不转发（否则本地视口无法平移，1:1 就没意义了）', async () => {
    const w = await mountSession()
    const oneToOneBtn = w.findAll('.rd-actions button').find((b) => b.text() === '1:1')!
    await oneToOneBtn.trigger('click')
    await nextTick()
    sendWheel.mockClear()
    await w.find('.rd-stage').trigger('wheel', { deltaY: 120, deltaMode: 0 })
    await nextTick()
    expect(sendWheel).not.toHaveBeenCalled()
    w.unmount()
  })
})

describe('焦点丢了也要能继续打字（双击选词、右键菜单之后）', () => {
  beforeEach(() => {
    sendKey.mockClear()
    sendText.mockClear()
  })

  it('画面区不可聚焦：点击的默认动作不会把焦点从中转框顶掉', async () => {
    const w = await mountSession()
    // `.rd-stage` 一旦带 tabindex，浏览器会在 mousedown 默认动作里把焦点给它，
    // 我们刚 focus() 的中转框立刻失焦，字母（走 input 事件）全部落空。
    expect(w.find('.rd-stage').attributes('tabindex')).toBeUndefined()
    w.unmount()
  })

  it('焦点落在 body 时，普通字符仍被送达对端，并把焦点收回中转框', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink').element as HTMLTextAreaElement
    sink.focus()
    expect(document.activeElement).toBe(sink)

    // 场景：用户在画面上双击（指针进过会话），随后选词 / 右键把焦点丢到 body。
    // 指针先落在画面区，是「用户正在操作远控」的证据（见 isSessionInputActive）。
    w.find('.rd-stage').element.dispatchEvent(
      new MouseEvent('pointerdown', { bubbles: true }),
    )
    sink.blur()
    expect(document.activeElement).not.toBe(sink)

    // 关键：事件从 body 发出来，target 不是中转框，所以 input 事件永远不会触发。
    // 若不在这里补发，用户看到的就是「按了没反应」。
    ;(document.activeElement ?? document.body).dispatchEvent(
      new KeyboardEvent('keydown', { code: 'KeyB', key: 'b', bubbles: true }),
    )
    await flushMacros()
    expect(sendText).toHaveBeenCalledWith('b')
    // 焦点自愈：下一次按键要有落点，否则输入法与粘贴还是用不了。
    expect(document.activeElement).toBe(sink)
    w.unmount()
  })

  it('在别的页面点空白后，不把按键劫持到远控', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink').element as HTMLTextAreaElement

    // 会话常驻：用户切到消息页，在空白处点一下（指针不在会话窗口内）。
    const elsewhere = document.createElement('div')
    document.body.appendChild(elsewhere)
    elsewhere.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }))
    sink.blur()
    sendText.mockClear()
    sendKey.mockClear()

    elsewhere.dispatchEvent(
      new KeyboardEvent('keydown', { code: 'KeyB', key: 'b', bubbles: true }),
    )
    await nextTick()
    expect(sendText).not.toHaveBeenCalled()
    expect(sendKey).not.toHaveBeenCalled()
    // 也不该把焦点抢到会话里，否则用户就再也点不动那个页面了。
    expect(document.activeElement).not.toBe(sink)
    elsewhere.remove()
    w.unmount()
  })

  it('可打印字符在 keydown 里发出，且**不**调用 preventDefault（否则输入法被打坏）', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink').element as HTMLTextAreaElement
    sink.focus()

    const ev = new KeyboardEvent('keydown', {
      code: 'KeyB',
      key: 'b',
      bubbles: true,
      cancelable: true,
    })
    sink.dispatchEvent(ev)
    await flushMacros()
    // 旧行为是「焦点在中转框就把字符交给 input 事件」，但那条通道一旦失灵
    // （右键菜单、选词、输入法、隐藏文本框在 WebView 里的差异），字母数字符号就
    // 永久打不进去，而回车/退格/粘贴走键码通道照常工作——用户看到的就是
    // 「只有字母数字符号打不出来」。现在 keydown 必须自己发出去。
    expect(sendText).toHaveBeenCalledWith('b')
    // 关键：绝不 preventDefault。本机 WKWebView 实测（微信拼音）：
    // preventDefault 会让同一个 keydown 派发两次，组合串被搅乱，中文彻底打不进去。
    expect(ev.defaultPrevented).toBe(false)
    w.unmount()
  })

  it('keydown 发过的字符，随后 input 回显不会重复发送', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink').element as HTMLTextAreaElement
    sink.focus()

    sink.dispatchEvent(
      new KeyboardEvent('keydown', { code: 'KeyB', key: 'b', bubbles: true, cancelable: true }),
    )
    await flushMacros()
    expect(sendText).toHaveBeenCalledTimes(1)

    // 不 preventDefault 的真实后果：浏览器确实会把这个字符插进中转框并触发 input。
    sink.value = 'b'
    sink.dispatchEvent(new InputEvent('input', { bubbles: true, data: 'b' }))
    await nextTick()
    // 同一个字符只应到达对端一次。
    expect(sendText).toHaveBeenCalledTimes(1)
    w.unmount()
  })

  it('中文上屏走 compositionend，且不会被随后的 input 回显多推一份', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink').element as HTMLTextAreaElement
    sink.focus()

    // 拼音组合期间：浏览器会派发 isComposing=true 的 input，这时绝不能取走内容
    // （取走等于抹掉输入法组合串，用户看到「中文根本打不进去」）。
    sink.value = 'nihao'
    sink.dispatchEvent(new InputEvent('input', { bubbles: true, isComposing: true }))
    await nextTick()
    expect(sendText).not.toHaveBeenCalled()

    // 上屏：compositionend 拿到最终结果。
    sink.value = '你好'
    sink.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true, data: '你好' }))
    await nextTick()
    expect(sendText).toHaveBeenCalledTimes(1)
    expect(sendText).toHaveBeenLastCalledWith('你好')

    // Chromium/WKWebView 在 compositionend 之后通常还会补一次 input（同一字符串）。
    sink.value = '你好'
    sink.dispatchEvent(new InputEvent('input', { bubbles: true }))
    await nextTick()
    // 不能推第二份，否则对端会「你好你好」。
    expect(sendText).toHaveBeenCalledTimes(1)
    w.unmount()
  })

  it('拼音 keydown 后 compositionstart 到达：拼音字母不发送，只发中文（主控端输入法时序修复）', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink').element as HTMLTextAreaElement
    sink.focus()

    // 模拟那台主控端：拼音字母 keydown 的 isComposing=false、keyCode 非 229。
    // 老代码会在 keydown 当下把 n/i/h/a/o 当英文发出去——正是日志里的现象。
    for (const ch of ['n', 'i', 'h', 'a', 'o']) {
      sink.dispatchEvent(
        new KeyboardEvent('keydown', {
          code: `Key${ch.toUpperCase()}`,
          key: ch,
          bubbles: true,
          cancelable: true,
        }),
      )
    }
    // 输入法组合开始（真实输入法在几毫秒后才派发，这里紧接着模拟）。
    sink.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
    await flushMacros()
    // 关键：拼音字母一个都不能发出去。
    expect(sendText).not.toHaveBeenCalled()

    // 上屏中文：compositionend 发中文，待发的拼音已被取消。
    sink.value = '你好'
    const endEvt = new CompositionEvent('compositionend', { bubbles: true })
    Object.defineProperty(endEvt, 'data', { value: '你好' })
    sink.dispatchEvent(endEvt)
    await nextTick()
    expect(sendText).toHaveBeenCalledTimes(1)
    expect(sendText).toHaveBeenLastCalledWith('你好')
    w.unmount()
  })

  it('compositionend 时 value 还没同步，用事件 data 兜底也能上屏（远端机器输入法时序差异）', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink').element as HTMLTextAreaElement
    sink.focus()

    // 某些输入法/内核：compositionend 先到，textarea.value 仍是空的。
    // 此时只能用 CompositionEvent.data 取到上屏文本——否则中文整段丢失。
    // （happy-dom 不实现 data 属性，手动补上以模拟真实浏览器行为。）
    sink.value = ''
    const endEvt = new CompositionEvent('compositionend', { bubbles: true })
    Object.defineProperty(endEvt, 'data', { value: '中文' })
    sink.dispatchEvent(endEvt)
    await nextTick()
    expect(sendText).toHaveBeenCalledTimes(1)
    expect(sendText).toHaveBeenLastCalledWith('中文')
    w.unmount()
  })

  it('连打多个字符时回显按顺序逐个配对，不会互相吞掉', async () => {
    const w = await mountSession()
    const sink = w.find('textarea.rd-input-sink').element as HTMLTextAreaElement
    sink.focus()

    // 三个 keydown 连续到达（真实高速打字）。
    for (const ch of ['a', 'b', 'a']) {
      const code = `Key${ch.toUpperCase()}`
      sink.dispatchEvent(
        new KeyboardEvent('keydown', { code, key: ch, bubbles: true, cancelable: true }),
      )
    }
    await flushMacros()
    expect(sendText).toHaveBeenCalledTimes(3)

    // 回显随后逐个到达。若用「只记最后一个字符」的实现，第二个 a 会被漏判。
    for (const ch of ['a', 'b', 'a']) {
      sink.value = ch
      sink.dispatchEvent(new InputEvent('input', { bubbles: true }))
    }
    await nextTick()
    expect(sendText).toHaveBeenCalledTimes(3)
    w.unmount()
  })

  it('右键不再弹系统菜单（那会把焦点带走）', async () => {
    const w = await mountSession()
    const stage = w.find('.rd-stage').element as HTMLElement
    const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true })
    stage.dispatchEvent(ev)
    await nextTick()
    // 默认动作被取消 = 系统菜单不会出现 = 焦点不会跑到菜单里。
    expect(ev.defaultPrevented).toBe(true)
    w.unmount()
  })

  it('焦点在别的输入框里时不劫持按键', async () => {
    const w = await mountSession()
    const outside = document.createElement('input')
    document.body.appendChild(outside)
    outside.focus()
    sendKey.mockClear()

    outside.dispatchEvent(
      new KeyboardEvent('keydown', { code: 'KeyD', key: 'd', bubbles: true }),
    )
    await nextTick()
    // 用户在别的界面上打字，不该被转发到远端。
    expect(sendKey).not.toHaveBeenCalled()
    outside.remove()
    w.unmount()
  })
})

describe('小窗状态下不把输入转发给对端', () => {
  it('滚轮增量在折算后才会发出（像素不被当成步数）', () => {
    // 鼠标一格典型值 100 → 1 步；触控板小数 → 至少 1 步，不会是 0 被丢弃。
    expect(wheelSteps(0, 100, 0)).toEqual({ x: 0, y: -1 })
    expect(wheelSteps(0, 3.5, 0).y).toBe(-1)
  })
})
