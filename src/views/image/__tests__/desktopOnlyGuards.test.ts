/**
 * 桌面专属能力在 Web 上必须有**友好守卫**。
 *
 * ## 背景（2026-10-15 浏览器巡检发现）
 *
 * 「图像处理」页在浏览器里完整可达（智能抠图 / 智能消除 / 换脸…），
 * 但那些能力依赖桌面客户端所在主机的本地 AI 模型。
 *
 * 同文件里 `runCutout` 已经有守卫：
 *
 *     if (!isTauri()) { errorMsg.value = '智能抠图需要桌面端支持（依赖本地 AI 模型）'; return }
 *
 * 而 `installRembg` / `cancelRemoveBg` / `ensureAiModel` **漏了** ——
 * 用户在浏览器点下去，提示条上会直接显示后端错误原文：
 *
 *     Web 端暂未实现命令: rembg_install
 *
 * 这既泄露内部命令名，也没有给出任何下一步指引
 * （与本轮修的 AI 助手面板是同一类问题）。
 *
 * ## 本测试锁什么
 *
 * 不要求"所有 Tauri API 都要守卫"（很多在 Web 有等价实现）；
 * 只锁**这一组已确认为桌面专属**的 API：
 * 调用它们的函数，函数体内**必须**出现 `isTauri()` 守卫。
 *
 * 这样新增同类按钮时，漏守卫会直接测红。
 */

import { describe, it, expect } from 'vitest'

const FILES = import.meta.glob('/src/views/image/ImageProcessor.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

/**
 * 已确认「只能在桌面客户端所在主机执行」的 API
 * （下载/安装本地 AI 模型、跑模型推理、取消进程内任务）。
 *
 * ⚠️ 判定依据是**读实现**，不是看名字。逐个核对过调用方：
 *   imageRemoveBg   → runCutout      （rembg 模型推理）
 *   aiLamaInpaint   → runErase       （lama 模型推理）
 *   rembgInstall    → installRembg   （本机 pip 安装 + 下载模型）
 *   aiModelEnsure   → ensureAiModel  （本机下载 AI 模型）
 *   removeBgCancel  → cancelRemoveBg（取消桌面进程内任务表的抠图任务）
 *
 * ★ 清单必须**覆盖全部调用点**：我第一版只列了 3 个，
 *   漏了 `imageRemoveBg` / `aiLamaInpaint` —— 那两个函数**当下**有守卫，
 *   但将来谁删掉守卫，测试**不会变红**。
 *   "防线只覆盖了部分已知点" 比 "没有防线" 更危险，因为它会让人以为有保护。
 */
const DESKTOP_ONLY_APIS = [
  'imageRemoveBg',
  'aiLamaInpaint',
  'rembgInstall',
  'aiModelEnsure',
  'removeBgCancel',
  'imageCompressWithOptions',
]

function source(): string {
  const hit = Object.entries(FILES).find(([k]) => k.endsWith('ImageProcessor.vue'))
  expect(hit, '未扫到 ImageProcessor.vue（glob 路径可能写错）').toBeTruthy()
  return hit![1]
}

/** 把文件切成 `async function 名(...) {` 起始的块（到下一个同级函数起始为止）。 */
function functionBlocks(src: string): Array<{ name: string; body: string }> {
  const starts = [...src.matchAll(/^(?:async )?function ([A-Za-z0-9_]+)\(/gm)].map((m) => ({
    name: m[1],
    at: m.index!,
  }))
  return starts.map((s, i) => ({
    name: s.name,
    body: src.slice(s.at, i + 1 < starts.length ? starts[i + 1].at : src.length),
  }))
}

describe('图像处理页的桌面专属守卫', () => {
  it('扫描本身有效（防 glob / 正则失效导致空转）', () => {
    const src = source()
    const blocks = functionBlocks(src)
    expect(src.length, '源码为空').toBeGreaterThan(1000)
    expect(blocks.length, '一个函数都没解析出来').toBeGreaterThan(10)
    // 至少要找到这些桌面 API 的调用点，否则本测试等于没测
    const found = DESKTOP_ONLY_APIS.filter((a) => src.includes(`getTauriAPI().${a}(`))
    expect(
      found.length,
      `只在源码里找到 ${found.length}/${DESKTOP_ONLY_APIS.length} 个目标 API —— ` +
        '若被改名或删除，请同步更新本测试的判定清单',
    ).toBe(DESKTOP_ONLY_APIS.length)
  })

  it('调用桌面专属 API 的函数必须有 isTauri() 守卫', () => {
    const src = source()
    const offenders: string[] = []
    for (const { name, body } of functionBlocks(src)) {
      const usesDesktopOnly = DESKTOP_ONLY_APIS.some((a) => body.includes(`getTauriAPI().${a}(`))
      if (usesDesktopOnly && !body.includes('isTauri()')) {
        offenders.push(name)
      }
    }
    expect(
      offenders,
      '以下函数会调用桌面专属 API，却没有 isTauri() 守卫：' + offenders.join(', ') + '\n' +
        '后果：浏览器里点这些按钮，提示条会直接显示\n' +
        '  「Web 端暂未实现命令: …」—— 泄露内部命令名且无指导性。\n' +
        '参照同文件 `runCutout` 的写法加守卫与可行动的中文说明。',
    ).toEqual([])
  })
})
