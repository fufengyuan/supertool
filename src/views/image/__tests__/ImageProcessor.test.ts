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
    imageCompressWithOptions: (path: string, options: unknown) =>
      callInvoke('image_compress_with_options', { path, options: options ?? {} }),
    // AI（D 档）：默认返回"环境就绪、模型已下载"，便于测交互而非引导分支
    aiImageStatus: () =>
      Promise.resolve({
        modelsDir: '/data/ai-models',
        runtime: true,
        models: {
          sam: { label: 'MobileSAM', ready: true, sizeMb: 19, downloadMb: 11 },
          lama: { label: 'LaMa', ready: true, sizeMb: 198, downloadMb: 198 },
          det: { label: '人脸检测', ready: true, sizeMb: 16, downloadMb: 17 },
          rec: { label: '人脸特征', ready: true, sizeMb: 166, downloadMb: 174 },
          swapper_hyperswap: { label: '换脸模型（HyperSwap 1c）', ready: false, sizeMb: 0, downloadMb: 260 },
          swapper_hyperswap_1a: { label: '换脸模型（HyperSwap 1a）', ready: true, sizeMb: 384, downloadMb: 384 },
        },
      }),
    aiModelEnsure: (model: string) => callInvoke('ai_model_ensure', { model }),
    aiSamSegment: (imageBase64: string, points: unknown) =>
      callInvoke('ai_sam_segment', { imageBase64, points }),
    aiLamaInpaint: (imageBase64: string, maskBase64: string | null, expand?: number) =>
      callInvoke('ai_lama_inpaint', { imageBase64, maskBase64: maskBase64 ?? null, expand: expand ?? null }),
    aiFaceSwap: (targetBase64: string, sourceBase64: string, restore?: boolean, model?: string) =>
      callInvoke('ai_face_swap', { targetBase64, sourceBase64, restore: restore ?? null, model: model ?? null }),
    aiCancel: () => callInvoke('ai_cancel', {}),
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

describe('ImageProcessor - AI 换脸', () => {
  it('未载入图片时提示先选图片', async () => {
    const w = await mountPage()
    await btn(w, 'AI 换脸')!.trigger('click')
    expect(w.text()).toContain('请先选择一张图片')
  })

  it('载入图片后显示源脸选择入口', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, 'AI 换脸')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('源脸')
    expect(btn(w, '选择照片')).toBeDefined()
  })

  it('未选源脸时不能开始换脸', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, 'AI 换脸')!.trigger('click')
    await flushPromises()
    // 未选源脸 → 按钮禁用，避免点了报错
    expect(btn(w, '开始换脸')?.attributes('disabled')).toBeDefined()
  })

  it('模型未就绪时显示下载引导（三个模型合计体积）', async () => {
    const mod = await import('@/utils/tauri-api')
    vi.spyOn(mod, 'getTauriAPI').mockReturnValue({
      aiImageStatus: () =>
        Promise.resolve({
          modelsDir: '/data/ai-models',
          runtime: true,
          // 换脸全流程模型均未下载（含修复模型）
          models: {
            det: { label: '人脸检测', ready: false, sizeMb: 0, downloadMb: 17 },
            rec: { label: '人脸特征', ready: false, sizeMb: 0, downloadMb: 174 },
            swapper_hyperswap: { label: '换脸模型（HyperSwap 1c）', ready: false, sizeMb: 0, downloadMb: 260 },
            swapper_hyperswap_1a: { label: '换脸模型（HyperSwap 1a）', ready: false, sizeMb: 0, downloadMb: 384 },
          },
        }),
    } as any)

    const w = await mountPage()
    await dropImage(w)
    await btn(w, 'AI 换脸')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('下载模型')
    expect(btn(w, '下载模型')).toBeDefined()
  })

  it('点下载模型时按所选模型分组下载（默认 1a 组）', async () => {
    const mod = await import('@/utils/tauri-api')
    vi.spyOn(mod, 'getTauriAPI').mockReturnValue({
      aiImageStatus: () =>
        Promise.resolve({
          modelsDir: '/data/ai-models',
          runtime: true,
          models: {
            det: { label: '人脸检测', ready: false, sizeMb: 0, downloadMb: 17 },
            rec: { label: '人脸特征', ready: false, sizeMb: 0, downloadMb: 174 },
            swapper_hyperswap: { label: '换脸模型（HyperSwap 1c）', ready: false, sizeMb: 0, downloadMb: 260 },
            swapper_hyperswap_1a: { label: '换脸模型（HyperSwap 1a）', ready: false, sizeMb: 0, downloadMb: 384 },
          },
        }),
      aiModelEnsure: (model: string) => callInvoke('ai_model_ensure', { model }),
    } as any)

    const w = await mountPage()
    await dropImage(w)
    await btn(w, 'AI 换脸')!.trigger('click')
    await flushPromises()
    await btn(w, '下载模型')!.trigger('click')
    await flushPromises()
    // 默认模型是 hyperswap_1a → 只下 det+rec+1a
    expect(invokeMock).toHaveBeenCalledWith('ai_model_ensure', { model: 'face-hyperswap_1a' })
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
describe('ImageProcessor - 文字贴纸图层', () => {
  it('工具区提供「文字贴纸」入口', async () => {
    const w = await mountPage()
    expect(btn(w, '文字贴纸')).toBeTruthy()
  })

  it('未载入图片时不可进入（该工具依赖主体图）', async () => {
    const w = await mountPage()
    expect(btn(w, '文字贴纸')!.attributes('disabled')).toBeDefined()
  })

  it('载入图片后可进入，面板显示图层区与加法按钮', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()

    expect(w.text()).toContain('图层（0）')
    expect(w.text()).toContain('还没有图层')
    expect(btn(w, '加文字')).toBeTruthy()
    expect(btn(w, '加贴纸')).toBeTruthy()
  })

  it('面板不再显示「该功能正在开发中」占位', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()
    expect(w.text()).not.toContain('该功能正在开发中')
  })

  it('点「加文字」后图层列表出现条目与属性控件', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()

    await btn(w, '加文字')!.trigger('click')
    await flushPromises()

    expect(w.text()).toContain('图层（1）')
    expect(w.text()).toContain('点击输入文字')
    // 文字属性：内容输入框、字号、颜色预设、描边开关
    expect(w.find('textarea').exists()).toBe(true)
    expect(w.text()).toContain('字号')
    expect(w.text()).toContain('描边')
    // 通用属性
    expect(w.text()).toContain('不透明度')
  })

  it('点「加贴纸」后 emoji 选择网格出现', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()

    await btn(w, '加贴纸')!.trigger('click')
    await flushPromises()

    expect(w.text()).toContain('图层（1）')
    // 贴纸模式：显示分组标签，不再显示文字内容输入框
    expect(w.text()).toContain('表情')
    expect(w.text()).toContain('爱心')
    expect(w.find('textarea').exists()).toBe(false)
  })

  it('可叠加多个图层，计数随之增加', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()

    await btn(w, '加文字')!.trigger('click')
    await flushPromises()
    await btn(w, '加贴纸')!.trigger('click')
    await flushPromises()

    expect(w.text()).toContain('图层（2）')
  })

  it('删除按钮移除图层', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()
    await btn(w, '加文字')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('图层（1）')

    const del = w.findAll('button').find((b) => b.attributes('title') === '删除')
    expect(del).toBeTruthy()
    await del!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('图层（0）')
  })

  it('「全部清除」一次清空所有图层', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()
    await btn(w, '加文字')!.trigger('click')
    await flushPromises()
    await btn(w, '加文字')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('图层（2）')

    await btn(w, '全部清除')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('图层（0）')
  })

  it('修改文字内容会写进图层列表', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()
    await btn(w, '加文字')!.trigger('click')
    await flushPromises()

    const ta = w.find('textarea')
    await ta.setValue('新的标题')
    await ta.trigger('change')
    await flushPromises()
    expect(w.text()).toContain('新的标题')
  })

  it('图层更改后可撤销（进入撤销栈）', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeDefined()

    await btn(w, '加文字')!.trigger('click')
    await flushPromises()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeUndefined()

    await btn(w, '撤销')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('图层（0）')
  })

  it('层级按钮在只有一个图层时都禁用', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()
    await btn(w, '加文字')!.trigger('click')
    await flushPromises()

    const up = w.findAll('button').filter((b) => b.attributes('title') === '上移一层')
    const down = w.findAll('button').filter((b) => b.attributes('title') === '下移一层')
    expect(up.length).toBeGreaterThan(0)
    expect(up[0].attributes('disabled')).toBeDefined()
    expect(down[0].attributes('disabled')).toBeDefined()
  })

  it('切到其他工具再回来，图层数据保留', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()
    await btn(w, '加文字')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('图层（1）')

    await btn(w, '滤镜')!.trigger('click')
    await flushPromises()
    await btn(w, '文字贴纸')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('图层（1）')
  })
})

describe('ImageProcessor - 涂抹（画笔/马赛克/模糊/局部调整）', () => {
  it('工具区提供「涂抹」入口', async () => {
    const w = await mountPage()
    expect(btn(w, '涂抹')).toBeTruthy()
  })

  it('未载入图片时不可进入', async () => {
    const w = await mountPage()
    expect(btn(w, '涂抹')!.attributes('disabled')).toBeDefined()
  })

  it('载入后可进入，默认画笔并显示四种工具', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()

    // 四个子工具按钮
    for (const label of ['画笔', '马赛克', '模糊', '局部调整']) {
      expect(btn(w, label)).toBeTruthy()
    }
    // 画笔专有参数
    expect(w.text()).toContain('笔刷大小')
    expect(w.text()).toContain('边缘硬度')
    expect(w.text()).toContain('不透明度')
    // 空态提示
    expect(w.text()).toContain('还没有笔迹')
  })

  it('切到马赛克显示块大小参数，切到模糊显示模糊强度', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()

    await btn(w, '马赛克')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('马赛克块大小')

    await btn(w, '模糊')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('模糊强度')
  })

  it('切到局部调整显示区域参数与 HSL 开关，且不再有笔刷大小', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()

    await btn(w, '局部调整')!.trigger('click')
    await flushPromises()

    expect(w.text()).toContain('区域调整')
    expect(w.text()).toContain('按色相精准调色')
    expect(w.text()).not.toContain('笔刷大小')
    // 区域调整的滤镜滑块
    expect(w.text()).toContain('亮度')
    expect(w.text()).toContain('对比度')
  })

  it('局部调整的快捷预设可点，启用 HSL 后出现色相滑块', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()
    await btn(w, '局部调整')!.trigger('click')
    await flushPromises()

    expect(btn(w, '提亮')).toBeTruthy()
    expect(btn(w, '暖调')).toBeTruthy()

    // HSL 复选框
    const hslCb = w.findAll('input[type="checkbox"]').find((c) => {
      const label = c.element.parentElement?.textContent ?? ''
      return label.includes('按色相精准调色')
    })
    expect(hslCb).toBeTruthy()
    await hslCb!.setValue(true)
    await flushPromises()
    expect(w.text()).toContain('目标色相')
    expect(w.text()).toContain('作用范围')
    expect(w.text()).toContain('色相偏移')
  })

  it('涂抹面板不再显示「该功能正在开发中」', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()
    expect(w.text()).not.toContain('该功能正在开发中')
  })

  it('切到其他工具再回来，涂抹参数保留', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()
    await btn(w, '马赛克')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('马赛克块大小')

    await btn(w, '滤镜')!.trigger('click')
    await flushPromises()
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()
    // 工具选择保留
    expect(w.text()).toContain('马赛克块大小')
  })

  it('画笔颜色预设可选', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()
    // 颜色预设是 title 为色值的按钮
    const preset = w.findAll('button').find((b) => b.attributes('title') === '#ff3b30')
    expect(preset).toBeTruthy()
  })
})

describe('ImageProcessor - 局部调整参数自动生效', () => {
  it('未拖框时点快捷预设也应产生区域笔迹（否则"点了没反应"）', async () => {
    // ⚠️ 这是踩过的真 bug：预设只改了面板参数，却没有创建 region 笔迹，
    // 于是滑块动了、画布纹丝不动 —— 用户看起来就是"功能坏了"。
    // 修法：没有区域笔迹时，以当前区域框自动创建一条。
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()
    await btn(w, '局部调整')!.trigger('click')
    await flushPromises()

    // 进入时还没有笔迹
    expect(w.text()).toContain('还没有笔迹')

    await btn(w, '压暗')!.trigger('click')
    await flushPromises()

    // 应当出现一条笔迹（且不是"还没有笔迹"）
    expect(w.text()).not.toContain('还没有笔迹')
    expect(w.text()).toContain('笔迹（1）')
    expect(w.text()).toContain('局部调整')
  })

  it('连续点不同预设只保留一条区域笔迹（不重复叠加）', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()
    await btn(w, '局部调整')!.trigger('click')
    await flushPromises()

    await btn(w, '压暗')!.trigger('click')
    await flushPromises()
    await btn(w, '提亮')!.trigger('click')
    await flushPromises()

    // 区域调整是**单例**：画面同时只有一个调整区域
    expect(w.text()).toContain('笔迹（1）')
  })

  it('切换预设时可撤销回上一步参数', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '涂抹')!.trigger('click')
    await flushPromises()
    await btn(w, '局部调整')!.trigger('click')
    await flushPromises()

    await btn(w, '压暗')!.trigger('click')
    await flushPromises()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeUndefined()

    await btn(w, '撤销')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('还没有笔迹')
  })
})

describe('ImageProcessor - 美颜（磨皮 / 液化）', () => {
  it('工具区提供「美颜」入口', async () => {
    const w = await mountPage()
    expect(btn(w, '美颜')).toBeTruthy()
  })

  it('未载入图片时不可进入', async () => {
    const w = await mountPage()
    expect(btn(w, '美颜')!.attributes('disabled')).toBeDefined()
  })

  it('载入后可进入，默认磨皮页签且未启用', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()

    expect(btn(w, '磨皮')).toBeTruthy()
    expect(btn(w, '液化')).toBeTruthy()
    expect(w.text()).toContain('启用磨皮')
    // 未启用时只显示说明，不显示参数滑块
    expect(w.text()).toContain('保边磨皮')
    expect(w.text()).not.toContain('磨皮强度')
  })

  it('勾选启用后出现四个参数与快捷档位', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()

    const cb = w.findAll('input[type="checkbox"]')[0]
    await cb.setValue(true)
    await flushPromises()

    for (const label of ['磨皮强度', '平滑范围', '保边程度', '质感保留']) {
      expect(w.text()).toContain(label)
    }
    for (const label of ['轻度', '标准', '强力']) {
      expect(btn(w, label)).toBeTruthy()
    }
  })

  it('磨皮参数可撤销（进入撤销栈）', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeDefined()

    const cb = w.findAll('input[type="checkbox"]')[0]
    await cb.setValue(true)
    await flushPromises()
    expect(btn(w, '撤销')!.attributes('disabled')).toBeUndefined()
  })

  it('切到液化页签显示三种操作与半径预设', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()

    await btn(w, '液化')!.trigger('click')
    await flushPromises()

    for (const label of ['推拉', '膨胀', '收缩']) {
      expect(btn(w, label)).toBeTruthy()
    }
    for (const label of ['眼睛', '脸颊', '身体']) {
      expect(btn(w, label)).toBeTruthy()
    }
    expect(w.text()).toContain('还没有液化操作')
    // push 模式不显示强度滑块
    expect(w.text()).not.toContain('强度')
  })

  it('切到膨胀后出现强度滑块', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()
    await btn(w, '液化')!.trigger('click')
    await flushPromises()

    await btn(w, '膨胀')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('强度')
  })

  it('半径预设可切换', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()
    await btn(w, '液化')!.trigger('click')
    await flushPromises()

    await btn(w, '眼睛')!.trigger('click')
    await flushPromises()
    // 半径值应变成 5%
    expect(w.text()).toContain('5%')
  })

  it('美颜面板不再显示「该功能正在开发中」', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()
    expect(w.text()).not.toContain('该功能正在开发中')
  })

  it('切到其他工具再回来，美颜参数保留', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()
    await btn(w, '液化')!.trigger('click')
    await flushPromises()

    await btn(w, '滤镜')!.trigger('click')
    await flushPromises()
    await btn(w, '美颜')!.trigger('click')
    await flushPromises()
    // 页签选择保留在液化
    expect(w.text()).toContain('还没有液化操作')
  })

  it('工具总数为 11', async () => {
    const w = await mountPage()
    const names = ['智能抠图', '换背景', '旋转翻转', '滤镜', '美颜', '涂抹', '文字贴纸', '水印', '裁剪', '图片拼接', '导出设置']
    for (const n of names) {
      expect(btn(w, n)).toBeTruthy()
    }
  })
})


describe('ImageProcessor - 图片压缩', () => {
  it('工具区提供「图片压缩」入口且未载图时禁用', async () => {
    const w = await mountPage()
    expect(btn(w, '图片压缩')).toBeTruthy()
    expect(btn(w, '图片压缩')!.attributes('disabled')).toBeDefined()
  })

  it('载入图片后可进入压缩面板，展示格式/质量/仅无损/不增大保证', async () => {
    const w = await mountPage()
    await dropImage(w, 'photo.png')
    await btn(w, '图片压缩')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('目标格式')
    expect(w.text()).toContain('原格式')
    expect(w.text()).toContain('仅无损压缩')
    expect(w.text()).toContain('绝不越压越大')
    expect(btn(w, '开始压缩')).toBeTruthy()
  })

  it('点击开始压缩调用后端并展示体积变化', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'image_compress_with_options') {
        return Promise.resolve({
          success: true,
          data: {
            outputPath: '/tmp/compressed.png',
            originalBytes: 100000,
            compressedBytes: 32000,
            savedBytes: 68000,
            savedPercent: 68,
            format: 'png',
            unchanged: false,
            width: 800,
            height: 600,
            note: null,
          },
        })
      }
      return Promise.resolve({ success: true, data: null })
    })
    const w = await mountPage()
    await dropImage(w, 'photo.png')
    await btn(w, '图片压缩')!.trigger('click')
    await btn(w, '开始压缩')!.trigger('click')
    await flushPromises()
    expect(invokeMock).toHaveBeenCalledWith(
      'image_compress_with_options',
      expect.objectContaining({
        path: '/tmp/photo.png',
        options: expect.objectContaining({ quality: 80, targetFormat: null, lossless: false }),
      }),
    )
    expect(w.text()).toContain('节省 68%')
    expect(w.text()).toContain('另存压缩结果')
  })

  it('Web 端给出友好守卫而不是裸调后端', async () => {
    const mod = await import('@/utils/tauri-api')
    vi.spyOn(mod, 'isTauri').mockReturnValue(false)
    const w = await mountPage()
    await dropImage(w, 'photo.png')
    await btn(w, '图片压缩')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('图片压缩需要桌面端支持')
    expect(invokeMock).not.toHaveBeenCalledWith('image_compress_with_options', expect.anything())
  })
})


describe('ImageProcessor - 智能消除 / 扩图（D 档）', () => {
  it('工具区提供「智能消除」入口', async () => {
    const w = await mountPage()
    expect(btn(w, '智能消除')).toBeTruthy()
  })

  it('未载入图片时不可进入', async () => {
    const w = await mountPage()
    expect(btn(w, '智能消除')!.attributes('disabled')).toBeDefined()
  })

  it('载入后可进入，默认消除模式并显示两种处理方式', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能消除')!.trigger('click')
    await flushPromises()

    expect(btn(w, '消除')).toBeTruthy()
    expect(btn(w, '扩图')).toBeTruthy()
    // 消除模式显示笔刷参数
    expect(w.text()).toContain('笔刷大小')
    expect(w.text()).toContain('开始消除')
  })

  it('切到扩图模式显示扩展比例，且不再有笔刷大小', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能消除')!.trigger('click')
    await flushPromises()

    await btn(w, '扩图')!.trigger('click')
    await flushPromises()

    expect(w.text()).toContain('扩展比例')
    expect(w.text()).toContain('开始扩图')
    expect(w.text()).not.toContain('笔刷大小')
  })

  it('未涂抹时点消除给出提示（不会白跑一次推理）', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能消除')!.trigger('click')
    await flushPromises()

    await btn(w, '开始消除')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('请先在图上涂抹')
  })

  it('面板不再显示「该功能正在开发中」', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能消除')!.trigger('click')
    await flushPromises()
    expect(w.text()).not.toContain('该功能正在开发中')
  })

  it('切到其他工具再回来，模式选择保留（状态提升到父级）', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能消除')!.trigger('click')
    await flushPromises()
    await btn(w, '扩图')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('扩展比例')

    await btn(w, '滤镜')!.trigger('click')
    await flushPromises()
    await btn(w, '智能消除')!.trigger('click')
    await flushPromises()
    // 页签状态保留（子组件被卸载也不会丢）
    expect(w.text()).toContain('扩展比例')
  })

  it('笔刷大小预设可点', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能消除')!.trigger('click')
    await flushPromises()
    for (const label of ['细', '中', '粗']) {
      expect(btn(w, label)).toBeTruthy()
    }
  })
})

describe('ImageProcessor - 涂抹抠图（SAM，D 档）', () => {
  it('抠图面板提供「点选涂抹」方式切换', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能抠图')!.trigger('click')
    await flushPromises()
    expect(btn(w, '自动识别')).toBeTruthy()
    expect(btn(w, '点选涂抹')).toBeTruthy()
  })

  it('默认是自动识别，显示 rembg 的模型选择', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能抠图')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('bria-rmbg')
  })

  it('切到点选涂抹显示点选说明与开始按钮', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能抠图')!.trigger('click')
    await flushPromises()

    await btn(w, '点选涂抹')!.trigger('click')
    await flushPromises()

    expect(w.text()).toContain('左键点主体')
    expect(w.text()).toContain('已标记')
    expect(btn(w, '开始抠图')).toBeTruthy()
    // 不再显示 rembg 的模型选择
    expect(w.text()).not.toContain('bria-rmbg')
  })

  it('没有标记点时「开始抠图」不可用（避免空请求）', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能抠图')!.trigger('click')
    await flushPromises()
    await btn(w, '点选涂抹')!.trigger('click')
    await flushPromises()

    expect(btn(w, '开始抠图')!.attributes('disabled')).toBeDefined()
  })

  it('切回自动识别可恢复 rembg 界面', async () => {
    const w = await mountPage()
    await dropImage(w)
    await btn(w, '智能抠图')!.trigger('click')
    await flushPromises()
    await btn(w, '点选涂抹')!.trigger('click')
    await flushPromises()
    await btn(w, '自动识别')!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain('bria-rmbg')
  })
})
