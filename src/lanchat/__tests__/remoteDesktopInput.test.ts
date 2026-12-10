/**
 * 远控输入通道的换算规则。
 *
 * 这些测试锁住两条「静默失效」的根因——它们的共同点是**不报错**，
 * 只是没反应，所以只能靠单元测试固定判据：
 *
 * 1. 键名：引擎的键名表（client.rs 的 KEY_MAP）只有 VK_ 前缀的 Windows 风格名字。
 *    前端原先直接送浏览器 code（KeyA/Enter/ArrowUp），查不到就被 `if let Some` 跳过。
 * 2. 滚轮：引擎要的是「步数」而不是像素。触控板的小数会在 Tauri 反序列化成 i32 时
 *    整条丢掉，鼠标的 100+ 则会让远端一滚到底。
 */
import { describe, expect, it } from 'vitest'
import { mapKeyboardEvent, wheelSteps } from '../services/remoteDesktop'

/** 引擎 KEY_MAP 里真实存在的键名（从 third_party/rustdesk/src/client.rs 摘录）。 */
const ENGINE_KEYS = new Set([
  'VK_RETURN', 'VK_ESCAPE', 'VK_TAB', 'VK_BACK', 'VK_DELETE', 'VK_HOME', 'VK_END',
  'VK_PRIOR', 'VK_NEXT', 'VK_UP', 'VK_DOWN', 'VK_LEFT', 'VK_RIGHT', 'VK_INSERT',
  'VK_F1', 'VK_F2', 'VK_F3', 'VK_F4', 'VK_F5', 'VK_F6', 'VK_F7', 'VK_F8',
  'VK_F9', 'VK_F10', 'VK_F11', 'VK_F12',
  // 组合键用到的字母、数字与标点（KEY_MAP 里逐项存在，见 client.rs:5131-5149）。
  'VK_A', 'VK_C', 'VK_V', 'VK_X', 'VK_Z',
  'VK_0', 'VK_1',
  'VK_MINUS', 'VK_PLUS', 'VK_COMMA', 'VK_SLASH', 'VK_SEMICOLON',
  'VK_QUOTE', 'VK_LBRACKET', 'VK_RBRACKET', 'VK_BACKSLASH', 'VK_SPACE',
])

function keyEvent(code: string, mods: Partial<KeyboardEvent> = {}): KeyboardEvent {
  return { code, ctrlKey: false, metaKey: false, altKey: false, ...mods } as KeyboardEvent
}

describe('mapKeyboardEvent 产出引擎认识的键名', () => {
  it('回车、方向键、功能键都映射到 VK_ 名字', () => {
    expect(mapKeyboardEvent(keyEvent('Enter'))).toBe('VK_RETURN')
    expect(mapKeyboardEvent(keyEvent('ArrowUp'))).toBe('VK_UP')
    expect(mapKeyboardEvent(keyEvent('PageDown'))).toBe('VK_NEXT')
    expect(mapKeyboardEvent(keyEvent('F5'))).toBe('VK_F5')
  })

  it('所有映射结果都必须存在于引擎键名表里', () => {
    // 反向约束：加新键时忘了核对引擎表，这条会立刻失败，
    // 而不是等到用户报「某个键没反应」。
    for (const code of [
      'Enter', 'Escape', 'Tab', 'Backspace', 'Delete', 'Home', 'End',
      'PageUp', 'PageDown', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight',
      'Insert', 'F1', 'F12',
    ]) {
      const name = mapKeyboardEvent(keyEvent(code))
      expect(name, `${code} 应该有映射`).not.toBeNull()
      expect(ENGINE_KEYS.has(name!), `${code} → ${name} 不在引擎键名表里`).toBe(true)
    }
  })

  it('可打印字符不在这里处理（走 sendText，中文输入法与粘贴才对）', () => {
    expect(mapKeyboardEvent(keyEvent('KeyA'))).toBeNull()
    expect(mapKeyboardEvent(keyEvent('Digit5'))).toBeNull()
    expect(mapKeyboardEvent(keyEvent('Space'))).toBeNull()
  })

  it('修饰键不单独发送（作为标志位随每次按键带上）', () => {
    expect(mapKeyboardEvent(keyEvent('ShiftLeft'))).toBeNull()
    expect(mapKeyboardEvent(keyEvent('ControlRight'))).toBeNull()
    expect(mapKeyboardEvent(keyEvent('MetaLeft'))).toBeNull()
  })
})

describe('组合键：按住 Ctrl/Cmd 时字母标点必须发下去', () => {
  // 没有这一段，「复制粘贴没反应」会漏掉一半根因：复制 = Cmd+C，
  // 而对端认的是「物理键 VK_C + 修饰位」，不是文本字符。
  it('Cmd+C 发 VK_C（复制靠它，文字粘贴是另一条路）', () => {
    expect(mapKeyboardEvent(keyEvent('KeyC', { metaKey: true }))).toBe('VK_C')
    expect(mapKeyboardEvent(keyEvent('KeyC', { ctrlKey: true }))).toBe('VK_C')
  })

  it('Cmd+X / Cmd+A / Cmd+Z 都要发', () => {
    expect(mapKeyboardEvent(keyEvent('KeyX', { metaKey: true }))).toBe('VK_X')
    expect(mapKeyboardEvent(keyEvent('KeyA', { metaKey: true }))).toBe('VK_A')
    expect(mapKeyboardEvent(keyEvent('KeyZ', { metaKey: true }))).toBe('VK_Z')
  })

  it('Cmd+V 不发键名（否则对端会粘两次）', () => {
    // 粘贴靠本地 paste 事件把文本推过去；同时再发 VK_V 会让对端
    // 先粘它自己的剪贴板、再粘我们推的文本，结果两份。
    expect(mapKeyboardEvent(keyEvent('KeyV', { metaKey: true }))).toBeNull()
    expect(mapKeyboardEvent(keyEvent('KeyV', { ctrlKey: true }))).toBeNull()
  })

  it('组合键里的数字与标点也能发（KEY_MAP 里的确存在这些名字）', () => {
    expect(mapKeyboardEvent(keyEvent('Digit1', { metaKey: true }))).toBe('VK_1')
    expect(mapKeyboardEvent(keyEvent('Minus', { ctrlKey: true }))).toBe('VK_MINUS')
    expect(mapKeyboardEvent(keyEvent('BracketLeft', { metaKey: true }))).toBe('VK_LBRACKET')
  })

  it('映射结果全部能在引擎键名表里查到（防止再犯同一个错）', () => {
    const names = [
      mapKeyboardEvent(keyEvent('KeyC', { metaKey: true })),
      mapKeyboardEvent(keyEvent('KeyX', { metaKey: true })),
      mapKeyboardEvent(keyEvent('KeyA', { metaKey: true })),
      mapKeyboardEvent(keyEvent('KeyZ', { metaKey: true })),
      mapKeyboardEvent(keyEvent('Digit1', { metaKey: true })),
      mapKeyboardEvent(keyEvent('Minus', { ctrlKey: true })),
      mapKeyboardEvent(keyEvent('BracketLeft', { metaKey: true })),
    ]
    for (const n of names) {
      expect(n).not.toBeNull()
      expect(ENGINE_KEYS.has(n!), `${n} 不在引擎键名表里`).toBe(true)
    }
  })
})

describe('wheelSteps 把像素增量折成步数，并翻成协议方向', () => {
  // 协议方向的判据来自官方 Flutter 端：浏览器向下滚（deltaY > 0）发负值
  // （input_model.dart: `dy > 0 → dy = -accel`），服务端再 `y = -evt.y`。
  // 我们原先照着浏览器符号发，等于漏翻一次，用户看到的就是上下颠倒。

  it('触控板的小数不会变成 0（原先会因 i32 反序列化失败整条丢掉）', () => {
    const r = wheelSteps(0, 0.4, 0)
    expect(r.y).not.toBe(0)
    expect(Number.isInteger(r.y)).toBe(true)
  })

  it('鼠标一格 100 像素折成 1 步，而不是 100 步', () => {
    expect(wheelSteps(0, 100, 0).y).toBe(-1)
    expect(wheelSteps(0, -100, 0).y).toBe(1)
  })

  it('向下滚发负值（协议方向），与官方 Flutter 端一致', () => {
    expect(wheelSteps(0, 120, 0).y).toBeLessThan(0)
    expect(wheelSteps(0, -120, 0).y).toBeGreaterThan(0)
  })

  it('快速滑动也封顶在 3 步（与官方 Flutter 端一致）', () => {
    expect(wheelSteps(0, 900, 0).y).toBe(-3)
    expect(wheelSteps(0, -900, 0).y).toBe(3)
  })

  it('行模式（deltaMode=1）本来就是步数，不再折算', () => {
    expect(wheelSteps(0, 2, 1).y).toBe(-2)
  })

  it('水平滚动独立折算', () => {
    expect(wheelSteps(100, 0, 0).x).toBe(-1)
    expect(wheelSteps(-100, 50, 0)).toEqual({ x: 1, y: -1 })
  })

  it('零增量不产生事件', () => {
    expect(wheelSteps(0, 0, 0)).toEqual({ x: 0, y: 0 })
  })
})
