/**
 * AI 助手面板的错误提示必须是**面向用户**的。
 *
 * ## 回归背景（2026-10-14 浏览器实测）
 *
 * AI 助手的整个后端只存在于 `tauri/src/assistant/`
 * （7797 行、依赖 `AppHandle` 做流式事件），**Web 端未实现**。
 * 但「AI 配置助手」入口在 Web 上可达（侧栏按钮 + `/assistant` 路由），
 * 于是用户在面板里**直接看到内部错误串**：
 *
 *     Web 端暂未实现命令: assistant_get_state
 *
 * 这既泄露实现细节，对用户也没有指导意义 ——
 * 他不知道"命令"是什么、更不知道该怎么办。
 *
 * ## 本测试锁什么
 *
 * ① `AssistantChat.vue` 不得再把 `stateError` **原样**渲染；
 *    必须经 `friendlyStateError` 之类的转换。
 * ② 该转换必须把「暂未实现」类错误换成可行动的说明。
 *
 * 注意这**不是**要求把功能藏起来 —— 面板仍应提示不可用并引导配置，
 * 只是不把内部错误原文摊给用户。
 */

import { describe, it, expect } from 'vitest'

const FILES = import.meta.glob('/src/**/*.{ts,vue}', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

function chatSource(): [string, string] {
  const hit = Object.entries(FILES).find(([k]) => k.endsWith('AssistantChat.vue'))
  expect(hit, '未扫到 AssistantChat.vue（glob 路径可能写错）').toBeTruthy()
  return hit!
}

describe('AI 助手面板的错误提示', () => {
  it('不得把 stateError 原样渲染给用户', () => {
    const [, src] = chatSource()
    // 模板里直接插值原始错误 → 会把「Web 端暂未实现命令: xxx」摊给用户
    expect(
      src.includes('{{ stateError ||') || src.includes('{{ stateError }}'),
      '模板不应直接渲染 stateError —— 后端错误可能含内部命令名，' +
        '对用户既无意义又泄露实现细节。应经 friendlyStateError 转换。',
    ).toBe(false)
  })

  it('存在面向用户的错误转换，且覆盖「暂未实现」', () => {
    const [, src] = chatSource()
    expect(src, '未找到 friendlyStateError').toContain('friendlyStateError')
    // 必须识别「暂未实现」这类信号并替换为用户可理解的说明
    const hasUnimplBranch = /暂未实现|未实现命令|not implemented/i.test(src)
    expect(hasUnimplBranch, '转换逻辑应识别「暂未实现」类错误').toBe(true)
    // 替换文案应给出可行动信息（提到桌面客户端 / 浏览器版）
    expect(
      /桌面客户端|浏览器版/.test(src),
      '替换文案应说明「需在桌面客户端使用」，让用户知道下一步怎么做',
    ).toBe(true)
  })

  it('扫描本身有效（防 glob 写错导致空转）', () => {
    expect(Object.keys(FILES).length).toBeGreaterThan(100)
  })
})
