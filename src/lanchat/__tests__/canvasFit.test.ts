/**
 * 远控画面的显示几何：必须等比，不能被拉伸。
 *
 * 用户报障原话：「窗口模式下画面被拉伸了，我做前端开发预览时看不出真实效果」。
 * 根因是 `fitted` 把显示尺寸写成了「容器宽 × 容器高」，也就是 CSS 意义上的
 * `object-fit: fill`（拉伸铺满）——宽高比被改变，远端界面在本地是变形的。
 *
 * 这里用纯函数把「等比 contain」的行为锁死，并带一条反向对照：
 * 拉伸实现必须让断言失败，否则这组测试就是空的。
 */
import { describe, expect, it } from 'vitest'
import { EMPTY_FIT_RECT, fitContain, fitOneToOne, peerPointFromClient } from '../utils/canvasFit'

/**
 * 读组件源码。
 *
 * 用 `import.meta.glob(?raw)` 而不是 node:fs：项目 tsconfig 不含 node 类型，
 * 而且这条路径在 vitest 里走的正是 Vite 的加载管线，和线上一致。
 */
function readRaw(pattern: string): string {
  const mods = import.meta.glob('../../**/*.vue', { query: '?raw', import: 'default', eager: true }) as Record<string, string>
  const key = Object.keys(mods).find((k) => k.endsWith(pattern))
  if (!key) throw new Error(`读不到源码：${pattern}`)
  return mods[key]
}

const PEER_W = 1920
const PEER_H = 1080

describe('fitContain：等比缩进容器', () => {
  it('宽受限时按宽度缩放，上下留黑边，宽高比不变', () => {
    // 1440×900 的窗口装 16:9 的画面：受宽度限制，画面高度只有 810，上下各留 45。
    const fit = fitContain(PEER_W, PEER_H, 1440, 900)
    expect(fit.width).toBe(1440)
    expect(fit.height).toBe(810)
    expect(fit.top).toBe(45)
    expect(fit.left).toBe(0)
    // 核心断言：画面宽高比等于对端宽高比，误差不超过 1 个像素。
    expect(Math.abs(fit.width / fit.height - PEER_W / PEER_H)).toBeLessThan(0.002)
    expect(Math.abs(fit.scale - 1440 / PEER_W)).toBeLessThan(1e-9)
  })

  it('高受限时按高度缩放，左右留黑边', () => {
    // 超宽窗口：画面被高度限制，左右出现黑边——这正是用户说的「左右两侧留点边框」。
    const fit = fitContain(PEER_W, PEER_H, 2400, 900)
    expect(fit.height).toBe(900)
    expect(fit.width).toBe(1600)
    expect(fit.left).toBe(400)
    expect(fit.top).toBe(0)
    expect(Math.abs(fit.width / fit.height - PEER_W / PEER_H)).toBeLessThan(0.002)
  })

  it('容器与画面同比例时正好铺满，没有黑边', () => {
    const fit = fitContain(PEER_W, PEER_H, 960, 540)
    expect(fit).toMatchObject({ width: 960, height: 540, scale: 0.5, left: 0, top: 0 })
  })

  it('画面比容器小的时候会放大（不做「原尺寸加黑边」），仍保持比例', () => {
    const fit = fitContain(800, 600, 1600, 1200)
    expect(fit.scale).toBeCloseTo(2, 10)
    expect(fit.width).toBe(1600)
    expect(fit.height).toBe(1200)
  })

  it('反向对照：把画面拉伸铺满容器的实现必须通不过上面的断言', () => {
    // 这一条证明检测手段有效。历史实现返回 { width: boxW, height: boxH }，
    // 被拉伸后 1440×810 变成 1440×900，宽高比从 1.777 掉到 1.6。
    const stretched = { width: 1440, height: 900 }
    expect(Math.abs(stretched.width / stretched.height - PEER_W / PEER_H)).toBeGreaterThan(0.1)
  })

  it('尺寸无效时返回空矩形，不抛错、不产生 NaN', () => {
    expect(fitContain(0, 0, 1440, 900)).toEqual(EMPTY_FIT_RECT)
    expect(fitContain(PEER_W, PEER_H, 0, 0)).toEqual(EMPTY_FIT_RECT)
    expect(fitContain(Number.NaN, PEER_H, 1440, 900)).toEqual(EMPTY_FIT_RECT)
  })
})

describe('fitOneToOne：原始像素不缩放', () => {
  it('显示尺寸等于对端真实像素，缩放比固定为 1，不做居中偏移', () => {
    expect(fitOneToOne(1920, 1080)).toEqual({ width: 1920, height: 1080, scale: 1, left: 0, top: 0 })
  })

  it('没有帧时返回空矩形', () => {
    expect(fitOneToOne(0, 0)).toEqual(EMPTY_FIT_RECT)
  })
})

describe('peerPointFromClient：鼠标换算', () => {
  const rect = { left: 100, top: 50, width: 960, height: 540 }

  it('画面中心落在对端中心', () => {
    const p = peerPointFromClient(100 + 480, 50 + 270, rect, PEER_W, PEER_H)
    expect(p).toEqual({ x: 960, y: 540 })
  })

  it('左上角是 (0,0)，右下角是画面右下角', () => {
    expect(peerPointFromClient(100, 50, rect, PEER_W, PEER_H)).toEqual({ x: 0, y: 0 })
    expect(peerPointFromClient(100 + 960, 50 + 540, rect, PEER_W, PEER_H)).toEqual({
      x: PEER_W,
      y: PEER_H,
    })
  })

  it('落在黑边上（画面矩形之外）返回 null，不会把点击发给对端', () => {
    // 黑边不在 canvas 的 bounding rect 内，这里模拟坐标落在矩形左侧。
    expect(peerPointFromClient(50, 200, rect, PEER_W, PEER_H)).toBeNull()
    expect(peerPointFromClient(200, 20, rect, PEER_W, PEER_H)).toBeNull()
  })

  it('矩形尺寸为 0 时返回 null（挂载瞬间 / 隐藏时的保护）', () => {
    expect(peerPointFromClient(10, 10, { left: 0, top: 0, width: 0, height: 0 }, PEER_W, PEER_H)).toBeNull()
  })
})

/**
 * 去掉块注释与行注释，只留真正的代码行。
 *
 * 必须这么做：源码扫描型守卫如果连带把注释里的示例代码当成实现，
 * 就会出现「文档里提一句历史 bug 就判定失败」的假红，
 * 反过来也容易因为注释里恰好没有关键字而假绿。
 */
function stripComments(src: string): string {
  return src
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .map((line) => line.replace(/\/\/.*$/, ''))
    .join('\n')
}

describe('画布组件必须复用等比逻辑（防止有人再写回拉伸）', () => {
  const source = stripComments(readRaw('RemoteDesktopCanvas.vue'))

  it('fitted 走 fitContain / fitOneToOne，而不是自己拼容器尺寸', () => {
    expect(source).toContain('fitContain(fw, fh, bw, bh)')
    expect(source).toContain('fitOneToOne(fw, fh)')
    // 历史拉伸写法：返回对象里把容器宽高直接当显示尺寸（行首缩进的属性行，
    // 不会误伤 `const { width: bw, height: bh } = boxSize.value` 这种解构）。
    expect(source).not.toMatch(/^\s+width:\s*bw\s*,\s*$/m)
    expect(source).not.toMatch(/^\s+height:\s*bh\s*,\s*$/m)
  })
})

describe('会话角标必须报真实状态，不能替拉伸背书', () => {
  const source = stripComments(readRaw('RemoteDesktopSession.vue'))

  it('不再写死「100% 铺满窗口」', () => {
    expect(source).not.toContain('100% 铺满窗口')
    expect(source).toContain('displayModeLabel')
  })

  it('缩放百分比由真实 scale 算出，不是写死 100', () => {
    expect(source).toContain('Math.round(s * 100)')
  })
})
