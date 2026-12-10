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
import {
  bgraToRgbaBytewise,
  bgraToRgbaInto,
  mapKeyboardEvent,
  wheelSteps,
} from '../services/remoteDesktop'

/**
 * 引擎键名表，**直接从源码读**。
 *
 * 之前是手工抄一份在这里，等于「测试和被测代码各记一份事实」，两边会各自漂移：
 * 引擎升级删了某个键名，测试照样通过，线上键盘照样静默失效。
 * 源码是唯一事实来源。
 *
 * 用 `import.meta.glob('?raw')` 而不是 `node:fs`：tsconfig 未启用 node 类型，
 * `node:fs` 会报 TS2591 并让构建失败（仓库既有范式，见
 * `src/views/logs/__tests__/searchFailureState.test.ts`）。
 */
const ENGINE_SRC = Object.values(
  import.meta.glob('../../../third_party/rustdesk/src/client.rs', {
    query: '?raw',
    import: 'default',
    eager: true,
  }) as Record<string, string>,
)[0]

const ENGINE_KEYS = new Set(
  [...(ENGINE_SRC ?? '').matchAll(/\("(VK_[A-Z0-9_]+)",/g)].map((m) => m[1]),
)

function keyEvent(code: string, mods: Partial<KeyboardEvent> = {}): KeyboardEvent {
  return { code, ctrlKey: false, metaKey: false, altKey: false, ...mods } as KeyboardEvent
}

describe('引擎键名表本身可读（防止空表让下面的断言空转）', () => {
  it('从 client.rs 解析出了完整的 110 个键名', () => {
    // 这条是整套键名断言的地基：如果 glob 路径写错、解析正则失效，
    // ENGINE_KEYS 会是空集合，那么「所有键名都在表里」会无条件通过，
    // 测试看着全绿，实际什么都没验证。
    expect(ENGINE_KEYS.size, '没读到引擎键名表（glob 路径或正则失效？）').toBe(110)
    expect(ENGINE_KEYS.has('VK_RETURN')).toBe(true)
    expect(ENGINE_KEYS.has('VK_UP')).toBe(true)
  })
})

describe('引擎的 macOS 滚轮特例不能吞掉嵌入式路径', () => {
  it('client.rs 里那段「改写成触控板并乘 3」必须排除 tauri-embed', () => {
    // 背景：macOS 原生 GUI 收到的滚轮是 ±1 的弱语义符号，引擎因此把它改写成
    // 触控板事件并乘 3。但嵌入式路径给的是**已折算好的步数**，再乘 3 会让
    // 对端只滚 3 个像素，表现就是「滚轮完全没反应」（2026-12-10 实测）。
    // 这条断言锁住 cfg 里的 `not(feature = "tauri-embed")`，防止被改回去。
    const idx = (ENGINE_SRC ?? '').indexOf('fn check_scroll_on_mac')
    expect(idx, '找不到 check_scroll_on_mac（源码结构变了？）').toBeGreaterThan(-1)
    const call = (ENGINE_SRC ?? '').indexOf('if check_scroll_on_mac(mask, x, y)')
    expect(call, '找不到 check_scroll_on_mac 的调用点').toBeGreaterThan(-1)
    // 取调用点往上 300 字符内的 cfg 属性。
    const cfg = (ENGINE_SRC ?? '').slice(Math.max(0, call - 400), call)
    expect(cfg, '滚轮特例的 cfg 没有排除 tauri-embed，嵌入式的步数会被乘 3 变成 3 像素').toContain(
      'not(feature = "tauri-embed")',
    )
  })
})

/**
 * 帧像素通道（BGRA → RGBA）。
 *
 * 这条通道每帧都要跑一遍，1080p 一帧 207 万像素。它坏了不是「报错」而是
 * 「颜色不对」或「画面卡」——两种都很难从用户描述里定位，所以用断言钉死：
 * 颜色顺序必须正确，且**不能**每帧分配新数组（那是卡顿的来源之一）。
 */
describe('BGRA→RGBA：颜色顺序正确，且不额外分配缓冲', () => {
  /** 造一个只有 2 个像素的画面：纯红、纯蓝（BGRA 存储）。 */
  function twoPixels() {
    // 纯红 RGB(255,0,0) 在 BGRA 里是 [0,0,255,255]；
    // 纯蓝 RGB(0,0,255) 在 BGRA 里是 [255,0,0,255]。
    return new Uint8Array([0, 0, 255, 255, 255, 0, 0, 255])
  }

  it('写出 RGBA 顺序（红仍是红，蓝仍是蓝，不能红蓝互换）', () => {
    const out = new Uint8ClampedArray(8)
    expect(bgraToRgbaInto(twoPixels(), out)).toBe(true)
    // 红：R=255,G=0,B=0,A=255
    expect([...out.slice(0, 4)]).toEqual([255, 0, 0, 255])
    // 蓝：R=0,G=0,B=255,A=255
    expect([...out.slice(4, 8)]).toEqual([0, 0, 255, 255])
  })

  it('Uint32 快路径与逐字节慢路径结果完全一致', () => {
    // 覆盖各种 alpha / 通道组合，避免掩码写错只在某些值上暴露。
    const n = 64
    const src = new Uint8Array(n * 4)
    for (let i = 0; i < src.length; i++) src[i] = (i * 37 + 11) & 0xff
    const fast = new Uint8ClampedArray(n * 4)
    const slow = new Uint8ClampedArray(n * 4)
    expect(bgraToRgbaInto(src, fast)).toBe(true)
    bgraToRgbaBytewise(src, slow)
    expect([...fast]).toEqual([...slow])
  })

  it('输出缓冲不够长时拒绝写入（返回 false，由调用方兜底）', () => {
    expect(bgraToRgbaInto(twoPixels(), new Uint8ClampedArray(4))).toBe(false)
  })

  it('1080p 转换不新分配大数组（每帧分配 8.3MB 会直接拖慢主线程）', () => {
    // 只看写法：函数体里不能出现 `new Uint8ClampedArray(` / `new Uint8Array(`。
    // 一旦有人「顺手」改回返回新数组的实现，这条会失败。
    const src = bgraToRgbaInto.toString()
    expect(src).not.toMatch(/new Uint8ClampedArray\(/)
    expect(src).not.toMatch(/new Uint8Array\(/)
    // 同时也要求别再逐字节跑 4 次赋值（1/4 的循环次数是这次优化的核心）。
    expect(src).not.toMatch(/i \+= 4/)
  })
})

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
    expect(wheelSteps(100, 0, 0)).toEqual({ x: -1, y: 0 })
    expect(wheelSteps(-100, 0, 0)).toEqual({ x: 1, y: 0 })
  })

  it('斜向滑动只发主导轴（两轴同发会让对端画面乱窜）', () => {
    // 与官方 Flutter 端一致：谁的绝对值大就只发谁，另一个清零。
    expect(wheelSteps(-100, 50, 0)).toEqual({ x: 1, y: 0 })
    expect(wheelSteps(50, -100, 0)).toEqual({ x: 0, y: 1 })
  })

  it('零增量不产生事件', () => {
    expect(wheelSteps(0, 0, 0)).toEqual({ x: 0, y: 0 })
  })
})
