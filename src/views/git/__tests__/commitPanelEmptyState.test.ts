import { describe, it, expect } from 'vitest'

/**
 * 「没有文件变更」空态**只能在没有变更时出现**。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 在 `/tmp/demo_repo` 里改一个文件、加一个未跟踪文件后刷新，页面变成：
 *
 *     变更 2
 *     M 已修改 1   M index.js
 *     U 未跟踪 1   U newfile.txt
 *     没有文件变更            ← 同一屏，自相矛盾
 *
 * 用户看到「有 2 个变更」与「没有文件变更」并列，不知道该信哪个。
 *
 * ## 根因

 * 模板里空态是 `previewDiff` 那条 `v-if` 链的 `v-else-if`：
 *
 *     <div v-if="previewDiff" class="diff-preview-area">…</div>
 *     <div v-else-if="!loading" class="empty-files">没有文件变更</div>
 *
 * 也就是说 —— **只要没有 diff 预览、且不在加载中，就显示"没有文件变更"**，
 * 完全无视 `statusData` 里到底有没有文件。
 *
 * 修法：条件补上 `totalChanges === 0`。
 *
 * ## 为什么这条要写成源码级断言

 * `GitCommitPanel.vue` 是纯展示组件（数据全走 props/emit），
 * 但它依赖的 `statusData` 形状来自 `useGitManager`；
 * 在仓库既有范式里，这类"展示条件写错"的回归最适合源码级锁定
 * （同 `src/views/logs/__tests__/searchFailureState.test.ts`）。
 */

const MODS = import.meta.glob('../GitCommitPanel.vue', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>

const src = Object.values(MODS)[0]

describe('Git 提交面板：空态不得与变更列表并存', () => {
  it('读到 GitCommitPanel.vue', () => {
    expect(src, '读不到 GitCommitPanel.vue（glob 路径写错？）').toBeTruthy()
  })

  /** ★ 核心：空态条件必须包含「没有变更」 */
  it('空态条件必须同时判断 totalChanges === 0', () => {
    const s = src!
    // 定位那个 empty-files 块
    const i = s.indexOf('class="empty-files"')
    expect(i, '未找到 empty-files 块').toBeGreaterThan(-1)
    // 往上取它所在标签的开头
    const tagStart = s.lastIndexOf('<div', i)
    const tag = s.slice(tagStart, i)
    expect(
      tag.includes('totalChanges === 0'),
      '空态必须要求「没有变更」—— 原条件只有 `!loading`，' +
        '会导致「变更 2」与「没有文件变更」同屏并列（浏览器实测）。\n实际标签：' + tag,
    ).toBe(true)
    expect(
      tag.includes('!loading'),
      '空态仍应排除加载中状态（否则加载时会闪一下"没有文件变更"）',
    ).toBe(true)
  })

  /** 反向：不能把条件写反成"有变更时才显示空态" */
  it('不得使用相反的判断', () => {
    const s = src!
    const i = s.indexOf('class="empty-files"')
    const tagStart = s.lastIndexOf('<div', i)
    const tag = s.slice(tagStart, i)
    expect(
      /totalChanges\s*===\s*0/.test(tag),
      '应为 `totalChanges === 0`',
    ).toBe(true)
    expect(
      /totalChanges\s*>\s*0/.test(tag),
      '不得写成 `totalChanges > 0`（那是"有变更时显示没有变更"，完全反了）',
    ).toBe(false)
  })

  /** 变更列表本身仍应存在（防止"删掉列表让空态不再矛盾"的假修） */
  it('变更列表与分组仍然存在', () => {
    const s = src!
    expect(s.includes('class="file-list"'), '文件变更列表不应被移除').toBe(true)
    for (const g of ['modified', 'added', 'deleted', 'untracked', 'conflicted']) {
      expect(s.includes(`statusData.${g}.length`), `应仍按 ${g} 分组渲染`).toBe(true)
    }
  })
})
