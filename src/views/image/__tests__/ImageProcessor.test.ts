/**
 * ImageProcessor 测试。
 *
 * # 说明
 *
 * 本文件在「图像处理」升级为 canvas 编辑器后**整体重写**。
 *
 * 旧测试针对的是"选功能 → 填参数 → 点执行"的旧 UI（`activeFunction` /
 * `cropX` / `resizeWidth` 等），那套界面已被替换，测试随之失效。
 * 那些功能（压缩/尺寸/格式转换/裁剪）会在后续迭代以新的交互回归，
 * 届时补对应测试；**现在不保留针对已删除界面的断言** —— 那只会让
 * 测试套件变成"永远修不好的红灯"。
 *
 * 当前覆盖：新编辑器的工具切换、抠图入口、导出、撤销/重做、快捷键、错误处理。
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { defineComponent } from 'vue'

// ── Mocks ──────────────────────────────────────────────────────────────────

const invokeMock = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  convertFileSrc: vi.fn((path: string) => `asset://localhost/${encodeURIComponent(path)}`),
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
  save: vi.fn(),
}))

vi.mock('@tauri-apps/plugin-fs', () => ({
  stat: vi.fn().mockResolvedValue({ size: 1024 }),
  writeFile: vi.fn(),
  copyFile: vi.fn(),
}))

vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({
    onDragDropEvent: vi.fn().mockResolvedValue(() => {}),
  }),
}))

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}))

/**
 * 统一层 mock：映射到底层 invoke，保留"断言传了什么参数"的能力。
 * 组件已从裸 invoke 迁到 `getTauriAPI()`，故这里 mock 统一层。
 */
vi.mock('@/utils/tauri-api', () => ({
  isTauri: () => true,
  getTauriAPI: () => ({
    rembgStatus: () =>
      Promise.resolve({ available: true, python: '/venv/bin/python', hint: null, candidates: [] }),
    rembgInstall: () => callInvoke('rembg_install', {}),
    removeBgCancel: () => callInvoke('remove_bg_cancel', {}),
    imageRemoveBg: (path: string, options: unknown) =>
      callInvoke('image_remove_bg', { path, options: options ?? null }),
  }),
}))

vi.mock('@/views/image/imageUrl', () => ({
  resolveImageUrl: (p: string) => Promise.resolve(`asset://localhost/${encodeURIComponent(p)}`),
}))

/**
 * 注入假解码器。
 *
 * jsdom **无法解码图片**：`Image` 不会触发 load，也没有 `createImageBitmap`，
 * 所以真实解码路径在测试里必然失败，"载入图片后"的所有断言都无法验证。
 * 这里替换成同步返回一个假画布源 —— 编辑器只关心"拿到尺寸"，不关心像素。
 */
vi.mock('@/composables/useImageEditor', async () => {
  const actual = await vi.importActual<typeof import('@/composables/useImageEditor')>(
    '@/composables/useImageEditor',
  )
  return {
    ...actual,
    useImageEditor: (opts: any) =>
      actual.useImageEditor({
        ...opts,
        decode: async () => ({
          // 一个最小的假源；jsdom 下 canvas 无真实实现，仅用于占位
          source: {} as CanvasImageSource,
          width: 800,
          height: 600,
        }),
      }),
  }
})

// 画布组件用轻量 stub：它的职责只是"把 canvas 元素交给父级"，
// 真正的绘制逻辑在 composable 与 imageOps 里，由各自单测覆盖。
vi.mock('@/components/image/ImageEditorCanvas.vue', () => ({
  default: defineComponent({
    name: 'ImageEditorCanvas',
    props: ['canvas', 'hasImage', 'previewW', 'previewH', 'outputW', 'outputH'],
    emits: ['ready'],
    template: '<div class="canvas-stub" />',
  }),
}))

vi.mock('@/components/ui/SvgIcon.vue', () => ({
  default: defineComponent({
    name: 'SvgIcon',
    props: ['name', 'size'],
    template: '<span class="svg-icon-stub" :data-name="name" />',
  }),
}))

import ImageProcessor from '../ImageProcessor.vue'

/**
 * 把统一层方法转成对底层 `invoke` 的调用（返回已解包的数据）。
 *
 * 统一层在真实实现里会校验 `res.success` 并抛错；这里复刻该语义，
 * 否则"失败时显示错误"的测试会失效。
 */
async function callInvoke<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const res: any = await invokeMock(cmd, args)
  if (res && typeof res === 'object' && 'success' in res) {
    if (!res.success) { throw new Error(res.error || '处理失败') }
    return res.data as T
  }
  return res as T
}

// ── Helpers ────────────────────────────────────────────────────────────────

async function mountPage() {
  const wrapper = mount(ImageProcessor, { attachTo: document.body })
  await flushPromises()
  return wrapper
}

/**
 * 按可见文字找按钮。
 *
 * 用 **trim 后包含** 而不是 `includes` 直接匹配：`text()` 会带上按钮内的
 * 其他文本（图标 stub、徽标），但不会带 title —— 这里要求足够精确，
 * 避免匹配到"文本里恰好提到该词"的其他按钮。
 */
function btn(wrapper: ReturnType<typeof mount>, label: string) {
  return wrapper
    .findAll('button')
    .find((b) => b.text().replace(/\s+/g, '').includes(label.replace(/\s+/g, '')))
}

/** 造一个带 path 的 File（模拟 Tauri 拖拽）。 */
function droppedFile(name = 'a.png', type = 'image/png') {
  const f = new File(['x'], name, { type })
  Object.defineProperty(f, 'path', { value: `/tmp/${name}` })
  return f
}

/** 通过拖拽载入图片。 */
async function dropImage(wrapper: ReturnType<typeof mount>, name = 'a.png', type = 'image/png') {
  await wrapper.find('.border-dashed').trigger('drop', {
    dataTransfer: { files: [droppedFile(name, type)] },
  })
  await flushPromises()
}

beforeEach(() => {
  invokeMock.mockReset()
  invokeMock.mockResolvedValue({ success: true, data: null })
})

afterEach(() => {
  vi.restoreAllMocks()
  document.body.innerHTML = ''
})

// ── Tests ──────────────────────────────────────────────────────────────────

describe('ImageProcessor - 工具切换', () => {
  it('默认进入智能抠图', async () => {
    const w = await mountPage()
    expect(btn(w, '智能抠图')?.classes()).toContain('bg-primary')
  })

  it('可以切到换背景', async () => {
    const w = await mountPage()
    await dropImage(w) // 先载图：未载图时该按钮禁用，点击不会生效
    await btn(w, '换背景')!.trigger('click')
    expect(btn(w, '换背景')?.classes()).toContain('bg-primary')
  })

  it('可以切到旋转翻转', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '旋转翻转')!.trigger('click')
    expect(btn(w, '旋转翻转')?.classes()).toContain('bg-primary')
  })

  it('已实现的功能不再显示占位文案', async () => {
    // 压缩/尺寸/格式转换已并入「导出设置」（作用于导出而非再走一遍后端），
    // 裁剪已实现 —— 这些工具都不应再显示"开发中"。
    const w = await mountPage()
    await dropImage(w)
    for (const label of ['裁剪', '导出设置']) {
      await btn(w, label)!.trigger('click')
      await flushPromises()
      expect(w.text()).not.toContain('正在开发中')
    }
  })

  it('裁剪面板提供启用开关与比例选择', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '裁剪')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('启用裁剪')

    // 比例选择只在启用后才渲染（未启用时露出一堆参数会让人困惑）
    expect(w.text()).not.toContain('1:1')
    const cb = w.findAll('input[type=checkbox]')[0]
    cb.setValue(true)
    await flushPromises()
    expect(w.text()).toContain('1:1')
    expect(w.text()).toContain('全幅')
  })

  it('导出设置面板提供格式与尺寸', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '导出设置')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('格式')
    expect(w.text()).toContain('输出尺寸')
    expect(w.text()).toContain('JPEG')
  })

  it('图片拼接已实现，显示上传入口而非占位文案', async () => {
    const w = await mountPage()
    await btn(w, '图片拼接')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('添加图片')
    expect(w.text()).not.toContain('正在开发中')
  })

  it('未载入图片时，需要图片的工具被禁用', async () => {
    const w = await mountPage()
    expect(btn(w, '智能抠图')!.attributes('disabled')).toBeDefined()
    expect(btn(w, '换背景')!.attributes('disabled')).toBeDefined()
    // 图片拼接不需要单张图片（自己管理图片列表）
    expect(btn(w, '图片拼接')!.attributes('disabled')).toBeUndefined()
  })

  it('未载入图片时提示先选图片', async () => {
    const w = await mountPage()
    await btn(w, '换背景')!.trigger('click')
    expect(w.text()).toContain('请先选择一张图片')
  })
})

describe('ImageProcessor - 抠图入口', () => {
  it('未载入图片时不显示抠图按钮', async () => {
    const w = await mountPage()
    // 无图时该按钮由 v-if 隐藏（而不是禁用）——避免给用户一个点了没反应的按钮
    expect(btn(w, '一键抠图')).toBeUndefined()
  })

  it('载入图片后抠图按钮可用', async () => {
    const w = await mountPage()
    await dropImage(w)
    expect(btn(w, '一键抠图')?.attributes('disabled')).toBeUndefined()
  })

  it('抠图依赖缺失时显示安装引导与一键安装按钮', async () => {
    const mod = await import('@/utils/tauri-api')
    vi.spyOn(mod, 'getTauriAPI').mockReturnValue({
      rembgStatus: () =>
        Promise.resolve({
          available: false,
          python: null,
          hint: '未安装 rembg\n安装方法：点一键安装',
          candidates: ['python3'],
        }),
    } as any)

    const w = await mountPage()
    await dropImage(w)
    await flushPromises()
    expect(w.text()).toContain('抠图依赖未安装')
    expect(btn(w, '一键安装')).toBeDefined()
  })

  it('未抠图时提示可先去抠图（换背景面板）', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '换背景')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('智能抠图')
  })
})

describe('ImageProcessor - 导出', () => {
  it('未载入图片时导出按钮不可用', async () => {
    const w = await mountPage()
    expect(btn(w, '导出图片')?.attributes('disabled')).toBeDefined()
  })

  it('载入图片后导出按钮可用', async () => {
    const w = await mountPage()
    await dropImage(w)
    expect(btn(w, '导出图片')?.attributes('disabled')).toBeUndefined()
  })
})

describe('ImageProcessor - 撤销/重做', () => {
  it('初始状态两者都不可用', async () => {
    const w = await mountPage()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeDefined()
    expect(btn(w, '重做')!.attributes('disabled')).toBeDefined()
  })

  it('旋转后撤销可用', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '旋转翻转')!.trigger('click')
    await flushPromises()
    await btn(w, '90°')!.trigger('click')
    await flushPromises()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeUndefined()
  })

  it('撤销后重做可用', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '旋转翻转')!.trigger('click')
    await flushPromises()
    await btn(w, '90°')!.trigger('click')
    await flushPromises()
    await btn(w, '撤销')!.trigger('click')
    await flushPromises()
    expect(btn(w, '重做')!.attributes('disabled')).toBeUndefined()
  })
})

describe('ImageProcessor - 快捷键', () => {
  it('Ctrl+Z 触发撤销', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '旋转翻转')!.trigger('click')
    await flushPromises()
    await btn(w, '90°')!.trigger('click')
    await flushPromises()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeUndefined()

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true }))
    await flushPromises()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeDefined()
  })
})

describe('ImageProcessor - 错误处理', () => {
  it('抠图失败时显示错误消息', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'image_remove_bg') {
        return Promise.resolve({ success: false, error: '模型加载失败' })
      }
      return Promise.resolve({ success: true, data: null })
    })

    const w = await mountPage()
    await dropImage(w)
    await btn(w, '一键抠图')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('模型加载失败')
  })

  it('清空文件后回到未载入状态', async () => {
    const w = await mountPage()
    await dropImage(w)
    expect(w.text()).toContain('a.png')

    await w.find('button[title="清除"]').trigger('click')
    await flushPromises()

    expect(w.text()).not.toContain('a.png')
    expect(btn(w, '一键抠图')).toBeUndefined()
  })
})

describe('ImageProcessor - 输入校验', () => {
  it('桌面端拖入任意文件都交给解码器判断（不靠扩展名拦截）', async () => {
    // Tauri 给拖入的文件附真实路径，任何扩展名都有。
    // 用扩展名/MIME 拦截会误杀"改了名的图片"，所以交给解码器 ——
    // 解不开才是真的不是图片。这里假解码器总能成功，故文件被接受。
    const w = await mountPage()
    await dropImage(w, 'renamed.txt', 'text/plain')
    expect(w.text()).toContain('renamed.txt')
    expect(w.text()).not.toContain('请选择图片文件')
  })

  it('Web 端没有路径时按 MIME 拦截非图片', async () => {
    // Web 端拿不到路径，只能用浏览器给的 MIME 判断
    const mod = await import('@/utils/tauri-api')
    vi.spyOn(mod, 'isTauri').mockReturnValue(false)

    const w = await mountPage()
    const plain = new File(['x'], 'a.txt', { type: 'text/plain' })
    // 不给 path —— 模拟 Web 端
    await w.find('.border-dashed').trigger('drop', { dataTransfer: { files: [plain] } })
    await flushPromises()
    expect(w.text()).toContain('请选择图片文件')
  })
})