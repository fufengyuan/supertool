import { describe, it, expect } from 'vitest'

/**
 * 日志搜索的**失败态与"无匹配"必须区分**
 * （2026-10-15 浏览器实测发现）。
 *
 * 现场复现：预设绑定的服务器是 127.0.0.1:22（本机无 SSH 服务），
 * 点「搜索」后端返回
 *
 *     {success:false, error:"日志搜索失败：1 台服务器全部连接或执行失败，
 *                          本次未取得任何日志。…Connection refused (os error 61)"}
 *
 * toast 会**正确弹出**这个错误，但主区域**同时**渲染「未找到匹配结果」：
 *
 *     <div v-if="queryMode==='search' && searchKeyword.trim() && !isSearching
 *                && displayLines.length===0 && hasSearched">
 *       <p>未找到匹配结果</p>
 *
 * toast 几秒后消失，那句话却**长期留在页面上** —— 用户极易读成
 * "日志里没有 ERROR"，把「根本没搜成」误当成「搜过了没有」。
 * 这是错误信息误导，不是功能缺陷：数据链路本身是好的。
 *
 * 本测试是**源码级**断言（LogAggregator.vue 约 3000 行，组件级测试成本过高；
 * 仓库既有范式是 `import.meta.glob('?raw')` 读源码 —— **不能用 `node:fs`**，
 * tsconfig 未启用 node 类型，会让 `pnpm build` 直接失败，见
 * `src/utils/__tests__/frontendCommandCoverage.test.ts` 的注释）。
 */

const mods = import.meta.glob('../LogAggregator.vue', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>

const src = Object.values(mods)[0]

describe('日志搜索：失败态与无匹配必须区分', () => {
  it('源码里存在 searchFailed 状态', () => {
    expect(src, '读不到 LogAggregator.vue 源码（glob 路径写错？）').toBeTruthy()
    expect(src!.includes('const searchFailed = ref(false)'), '缺少 searchFailed 状态声明').toBe(true)
  })

  it('开始搜索时必须复位失败态', () => {
    // 复位必须出现在 hasSearched.value = true 附近（同一次搜索的开头），
    // 否则上一次失败的标记会残留到下一次搜索
    const idx = src!.indexOf('hasSearched.value = true')
    expect(idx, '找不到搜索开始处的 hasSearched 置位').toBeGreaterThan(-1)
    const window = src!.slice(idx - 120, idx + 120)
    expect(window, '搜索开始时应复位 searchFailed.value = false').toContain('searchFailed.value = false')
  })

  it('后端 success=false 与异常两条路径都要置位', () => {
    // 路径 A：tauriInvoke 不抛异常，走 result.success === false 的 else 分支
    // 路径 B：真正抛异常走 catch
    expect(
      src!.match(/toast\.error\(result\?\.error[\s\S]{0,80}?\n(\s*)searchFailed\.value = true/),
      'result.success === false 的分支应置位 searchFailed',
    ).toBeTruthy()
    expect(
      src!.match(/catch \(e: any\) \{\s*\n\s*searchFailed\.value = true/),
      'catch 分支应置位 searchFailed',
    ).toBeTruthy()
  })

  it('空态文案必须先判失败、再判无匹配', () => {
    // ⚠️ 不能用 `indexOf('未找到匹配结果')` 再往前找 —— 我在模板里写的
    //   **解释注释本身含这句话**，会命中注释那次（本会话第 6 次栽在
    //   "观测手段自身有噪声"上）。改成直接匹配**成对的渲染结构**：
    //   `<p v-if="searchFailed">…` 紧跟 `<p v-else>未找到匹配结果</p>`。
    const pair = src!.match(/<p v-if="searchFailed">([\s\S]{0,160}?)<\/p>\s*<p v-else>未找到匹配结果<\/p>/)
    expect(
      pair,
      '失败分支与"无匹配"分支必须成对且顺序正确（v-if="searchFailed" 在前，v-else 在后）',
    ).toBeTruthy()
    expect(
      pair![1].includes('搜索未成功'),
      '失败分支应给出明确文案（而非复用"未找到匹配结果"）',
    ).toBe(true)
  })
})
