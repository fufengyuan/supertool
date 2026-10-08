/**
 * 撤销栈粒度测试（**回归**）。
 *
 * # 为什么单独测 composable 而不是页面
 *
 * 页面测试里叠层组件只在 `displayW > 0` 时渲染，而 jsdom 下 canvas 的
 * `getBoundingClientRect()` 全为 0 → 叠层不挂载 → 拿不到组件实例派发事件。
 * 而这里要验证的"一次拖拽占几档历史"**纯粹是编辑器状态机的行为**，
 * 与 DOM 无关，直接测 composable 更准也更稳。
 *
 * # 这里守的是什么
 *
 * 拖拽类操作（涂抹 / 液化）的正确模型是：
 *   拖动全程 `setLive`（不写历史）→ 松手一次性 `commit`
 * 这样**一次拖拽 = 一档撤销**。
 *
 * 早先的实现是"首点 commit + 松手先删再 commit"，一次拖拽产生 **3 档**历史，
 * 用户撤销两次会让内容以中间态复活。这个测试防止它回归。
 */
import { describe, it, expect } from 'vitest'
import { ref, nextTick } from 'vue'
import { useImageEditor } from '@/composables/useImageEditor'
import {
  DEFAULT_STROKE,
  DEFAULT_LIQUIFY,
  type Stroke,
  type LiquifyOp,
} from '@/utils/imageOps'

/** 造一个假解码器（jsdom 无法解码图片）。 */
const fakeDecode = async () => ({
  source: {} as CanvasImageSource,
  width: 800,
  height: 600,
})

function setup() {
  const canvas = ref<HTMLCanvasElement | null>(null)
  const editor = useImageEditor({ canvas, previewMax: 400, decode: fakeDecode })
  return { editor }
}

describe('编辑器撤销栈粒度', () => {
  it('addStroke 占一档历史', async () => {
    const { editor } = setup()
    await editor.loadImage('x')
    await nextTick()

    editor.addStroke({
      ...DEFAULT_STROKE,
      kind: 'brush',
      points: [{ x: 0.5, y: 0.5 }],
      color: '#ff0000',
    })
    await nextTick()
    expect(editor.state.value.strokes.length).toBe(1)

    // 撤销一次即清空
    editor.undo()
    await nextTick()
    expect(editor.state.value.strokes.length).toBe(0)
    expect(editor.canUndo.value).toBe(false)
  })

  it('setLive 不写历史（拖动过程的正确用法）', async () => {
    const { editor } = setup()
    await editor.loadImage('x')
    await nextTick()
    expect(editor.canUndo.value).toBe(false)

    // 模拟"拖动全程 setLive"：多次调用都不应产生历史
    for (let i = 0; i < 5; i++) {
      editor.setLive((s) => {
        s.strokes = [
          ...s.strokes,
          {
            ...DEFAULT_STROKE,
            id: `draft-${i}`,
            kind: 'brush',
            points: [{ x: i / 10, y: 0.5 }],
          } as Stroke,
        ]
      })
      await nextTick()
    }
    expect(editor.canUndo.value).toBe(false)
    expect(editor.state.value.strokes.length).toBe(5)
  })

  it('一次涂抹（全程 setLive + 松手一次 commit）恰好一档历史', async () => {
    const { editor } = setup()
    await editor.loadImage('x')
    await nextTick()

    // 拖动过程：全部 setLive（草稿）
    const draftId = 'draft-1'
    editor.setLive((s) => {
      s.strokes = [
        ...s.strokes,
        {
          ...DEFAULT_STROKE,
          id: draftId,
          kind: 'brush',
          points: [{ x: 0.2, y: 0.5 }],
        } as Stroke,
      ]
    })
    await nextTick()
    editor.setLive((s) => {
      s.strokes = s.strokes.map((x) =>
        x.id === draftId
          ? { ...x, points: [...x.points, { x: 0.5, y: 0.5 }, { x: 0.8, y: 0.5 }] }
          : x,
      )
    })
    await nextTick()
    // 拖动中不该有历史
    expect(editor.canUndo.value).toBe(false)

    // 松手：清草稿 + 正式提交
    editor.setLive((s) => {
      s.strokes = s.strokes.filter((x) => x.id !== draftId)
    })
    editor.addStroke({
      ...DEFAULT_STROKE,
      kind: 'brush',
      points: [
        { x: 0.2, y: 0.5 },
        { x: 0.5, y: 0.5 },
        { x: 0.8, y: 0.5 },
      ],
    })
    await nextTick()

    expect(editor.state.value.strokes.length).toBe(1)
    expect(editor.state.value.strokes[0].points.length).toBe(3)

    // **关键**：撤销一次即完全清空（早先的实现需要 3 次）
    editor.undo()
    await nextTick()
    expect(editor.state.value.strokes.length).toBe(0)
    expect(editor.canUndo.value).toBe(false)
  })

  it('一次液化拖拽恰好一档历史', async () => {
    const { editor } = setup()
    await editor.loadImage('x')
    await nextTick()

    const draftId = 'draft-liq-1'
    const draft: LiquifyOp = {
      ...DEFAULT_LIQUIFY,
      id: draftId,
      kind: 'push',
      x: 0.4,
      y: 0.5,
      dx: 0,
      dy: 0,
    }
    editor.setLive((s) => {
      s.liquify = [...s.liquify, draft]
    })
    await nextTick()
    editor.setLive((s) => {
      s.liquify = s.liquify.map((o) => (o.id === draftId ? { ...o, dx: 0.2 } : o))
    })
    await nextTick()
    expect(editor.canUndo.value).toBe(false)

    // 松手转正
    editor.setLive((s) => {
      s.liquify = s.liquify.filter((o) => o.id !== draftId)
    })
    editor.addLiquify({ ...DEFAULT_LIQUIFY, kind: 'push', x: 0.4, y: 0.5, dx: 0.2, dy: 0 })
    await nextTick()

    expect(editor.state.value.liquify.length).toBe(1)
    editor.undo()
    await nextTick()
    expect(editor.state.value.liquify.length).toBe(0)
    expect(editor.canUndo.value).toBe(false)
  })

  it('位移为 0 时不提交（不产生空历史）', async () => {
    const { editor } = setup()
    await editor.loadImage('x')
    await nextTick()

    const draftId = 'draft-liq-2'
    editor.setLive((s) => {
      s.liquify = [...s.liquify, { ...DEFAULT_LIQUIFY, id: draftId, kind: 'push', dx: 0, dy: 0 }]
    })
    await nextTick()
    // 松手：位移为 0 → 只清草稿，不 commit
    editor.setLive((s) => {
      s.liquify = s.liquify.filter((o) => o.id !== draftId)
    })
    await nextTick()

    expect(editor.state.value.liquify.length).toBe(0)
    expect(editor.canUndo.value).toBe(false)
  })

  it('连做两次拖拽 → 两次撤销即回到初始', async () => {
    const { editor } = setup()
    await editor.loadImage('x')
    await nextTick()

    editor.addStroke({ ...DEFAULT_STROKE, kind: 'brush', points: [{ x: 0.2, y: 0.5 }] })
    await nextTick()
    editor.addStroke({ ...DEFAULT_STROKE, kind: 'brush', points: [{ x: 0.8, y: 0.5 }] })
    await nextTick()
    expect(editor.state.value.strokes.length).toBe(2)

    editor.undo()
    await nextTick()
    expect(editor.state.value.strokes.length).toBe(1)
    editor.undo()
    await nextTick()
    expect(editor.state.value.strokes.length).toBe(0)
    expect(editor.canUndo.value).toBe(false)
  })

  it('磨皮与液化各自独立占档（互不干扰）', async () => {
    const { editor } = setup()
    await editor.loadImage('x')
    await nextTick()

    editor.commit((s) => {
      s.smooth = { ...s.smooth, enabled: true, strength: 0.5 }
    })
    await nextTick()
    editor.addLiquify({ ...DEFAULT_LIQUIFY, kind: 'push', x: 0.4, y: 0.5, dx: 0.2, dy: 0 })
    await nextTick()

    expect(editor.state.value.smooth.enabled).toBe(true)
    expect(editor.state.value.liquify.length).toBe(1)

    editor.undo()
    await nextTick()
    expect(editor.state.value.liquify.length).toBe(0)
    expect(editor.state.value.smooth.enabled).toBe(true) // 磨皮不受影响

    editor.undo()
    await nextTick()
    expect(editor.state.value.smooth.enabled).toBe(false)
  })
})