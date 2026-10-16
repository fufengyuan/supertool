import { describe, it, expect } from 'vitest'

/**
 * Web 版不可用的备份入口必须**在点击前就说明**，而不是点了才报错。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 在浏览器版打开「设置 → 数据备份」点「完整备份 (.stbackup)」，得到：
 *
 *     导出失败: Web 端暂未实现命令: export_data
 *
 * `export_data` / `import_data` **两个命令都没有在 Web dispatch 注册**
 * （grep 三处 dispatch 文件均为 0），即浏览器版本就不提供这个能力。
 *
 * 真正的问题不是"不支持"，而是**界面把它当作可用呈现**：
 * 大按钮、`isExporting` 的禁用态、成功文案模板一应俱全，
 * 只有点下去才知道不行 —— 用户很容易以为是自己的环境或权限问题，
 * 反复重试，而不是"这个入口本来就不提供"。
 *
 * ## 修法（沿用项目既有范式）
 *
 * `ImageProcessor.vue` 已有 `isTauri()` 判断 + `desktopOnlyGuards.test.ts`
 * 的锁定方式；本处同样：
 *
 *   · 两个按钮 `:disabled="… || desktopOnly"` + `:title` 说明
 *   · Web 版在区块上方显示一条可见的 alert（不只是 tooltip，
 *     因为 tooltip 要悬停才发现）
 */

const FILES = import.meta.glob('../DataBackup.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

/** 剥掉行注释与块注释（断言只能看代码，不能看注释）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

describe('数据备份：Web 版入口必须先说明', () => {
  it('读到 DataBackup.vue', () => {
    expect(src, '读不到 DataBackup.vue（glob 路径写错？）').toBeTruthy()
  })

  /** ★ 必须有 desktopOnly 判定，且从 isTauri 推导 */
  it('存在由 isTauri 推导的 desktopOnly', () => {
    const code = stripComments(src!)
    expect(code.includes('isTauri'), '必须引入 isTauri（项目既有范式）').toBe(true)
    expect(
      /const desktopOnly = computed\(\(\) => !isTauri\(\)\)/.test(code),
      'desktopOnly 应由 !isTauri() 推导。',
    ).toBe(true)
  })

  /**
   * ★ 两个按钮都要禁用。
   *
   * ⚠️ 断言必须**精确到 :disabled 表达式本身**：
   *   我第一版只检查"按钮附近文本里含 desktopOnly"—— 而按钮上同时有
   *   `:title="desktopOnly ? …"`，于是探针撤掉 :disabled 里的条件后
   *   断言**仍然通过**（探针实测不咬）。tooltip 不能替代禁用。
   */
  it('导出与导入按钮的 :disabled 必须含 desktopOnly', () => {
    const code = stripComments(src!)
    for (const fn of ['exportFullBackup', 'importFullBackup']) {
      const at = code.indexOf(`@click="${fn}"`)
      expect(at, `未找到 ${fn} 按钮`).toBeGreaterThan(-1)
      const seg = code.slice(at, at + 320)
      const m = /:disabled="([^"]*)"/.exec(seg)
      expect(m, `${fn} 按钮应有 :disabled 绑定`).toBeTruthy()
      expect(
        /desktopOnly/.test(m![1]),
        `${fn} 的 :disabled 必须含 desktopOnly —— Web 版没有对应命令，` +
          `按钮可点只会得到"暂未实现命令"。实际表达式：${m![1]}`,
      ).toBe(true)
    }
  })

  /** ★ 不能只有 tooltip —— 要有可见的说明区块 */
  it('Web 版有可见的说明（不仅靠 hover tooltip）', () => {
    const code = stripComments(src!)
    const i = code.indexOf('v-if="desktopOnly"')
    expect(i, '应有 v-if="desktopOnly" 的可见提示区块 —— 只有 title 提示需要悬停才发现。').toBeGreaterThan(-1)
    const seg = code.slice(i, i + 420)
    expect(
      /桌面客户端|浏览器版/.test(seg),
      '提示文案要指明"需要桌面客户端/当前是浏览器版"，而不是笼统报错。\n实际：' + seg.slice(0, 160),
    ).toBe(true)
  })

  /** 反向：不能把命令名写进前端去"猜"可用性 */
  it('不得用捕获异常的方式冒充可用性检测', () => {
    const code = stripComments(src!)
    expect(
      /暂未实现命令/.test(code),
      '不得依赖"点了再说 error 里含暂未实现命令" —— 那正是本次要修的形态。',
    ).toBe(false)
  })
})
