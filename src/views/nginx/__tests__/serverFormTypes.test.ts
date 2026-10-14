/**
 * Nginx Server 表单的**布尔/数字类型契约**（源码级断言）。
 *
 * ## 回归背景（2026-10-14 浏览器实测）
 *
 * 在「Nginx → 选中预设 → Server → 新增 Server」保存时报：
 *
 *     保存失败: invalid type: integer `0`, expected a boolean
 *
 * 根因：`ssl` 在后端是 `bool`（`core/src/db/nginx.rs` 的
 * `NginxServer.ssl: bool`），而前端用 `v-model.number` + `:value="0/1"`
 * 绑成数字。web 侧 `add_nginx_server` 走
 * `serde_json::from_value::<NginxServer>` **严格**反序列化 —— 数字 0
 * 不能自动转 bool，于是整条保存链路失败。
 *
 * ## 为什么值得专门锁住
 *
 * 这是「跨语言类型边界」缺陷：TS 里 `0`/`false` 都是 falsy、
 * `v-if="form.ssl == 1"` 松散比较也能跑，**前端一切正常**；
 * 只有真正提交到 Rust 才炸。单测覆盖不到、类型检查也发现不了，
 * 只有真实点击保存才会暴露。
 *
 * 本测试断言：`ssl` 相关绑定必须是**布尔**语义，且不得回退成 `.number`。
 */

import { describe, it, expect } from 'vitest'

const FILES = import.meta.glob('../ServerPage.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

function readServerPage(): string {
  const entry = Object.entries(FILES).find(([k]) => k.includes('ServerPage.vue'))
  expect(entry, '未扫到 ServerPage.vue（glob 路径可能写错）').toBeTruthy()
  return entry![1]
}

describe('Nginx ServerPage 的 ssl 字段必须是布尔', () => {
  it('ssl 的 select 不能用 v-model.number，且 option 值必须是布尔', () => {
    const src = readServerPage()
    // 允许注释里出现 "v-model.number"（说明文字），所以先剥注释再匹配
    const code = src.replace(/<!--[\s\S]*?-->/g, '')

    const selectMatch = code.match(/<select[^>]*v-model[^>]*form\.ssl[^>]*>/)
    expect(selectMatch, '未找到绑定 form.ssl 的 select').toBeTruthy()
    expect(
      selectMatch![0],
      'form.ssl 不能使用 v-model.number —— 后端 NginxServer.ssl 是 bool，' +
        '发数字 0 会让 serde 反序列化失败（保存直接报 invalid type: integer）',
    ).not.toContain('v-model.number')

    // option 的 :value 必须是 true/false，不能是 0/1
    const options = [...code.matchAll(/<option\s+:value="([^"]+)">(关闭|开启)<\/option>/g)]
    expect(options.length, '未找到 ssl 的关闭/开启 option').toBeGreaterThanOrEqual(2)
    for (const [, value] of options) {
      expect(
        ['true', 'false'],
        `ssl 的 option 值应为布尔，实际是 ${value}`,
      ).toContain(value)
    }
  })

  it('表单初始值的 ssl 必须是布尔而非数字', () => {
    const src = readServerPage()
    const code = src.replace(/<!--[\s\S]*?-->/g, '')
    // 只取**字面量初始值**（在 reactive 表单对象里，形如 `ssl: false,`）。
    // 不能笼统匹配所有 `ssl:` —— 组装提交载荷时的 `ssl: form.value.ssl`
    // 是"原样透传"，本就该保持不定类型（值本身已是布尔）。
    const literals = [...code.matchAll(/ssl:\s*(0|1|true|false)\s*,/g)].map(m => m[1])
    expect(literals.length, '未找到 ssl 的布尔字面量初始值').toBeGreaterThan(0)
    for (const v of literals) {
      expect(
        ['true', 'false'],
        `ssl 初始值应为布尔字面量（后端 NginxServer.ssl 是 bool），实际是 ${v}`,
      ).toContain(v)
    }
  })

  /** 反向护栏：http2 是 i64 三态（0/1/2），**必须保持** .number，别被一起"修"掉。 */
  it('http2 仍保持 v-model.number（它是 i64 三态，不是布尔）', () => {
    const src = readServerPage()
    const code = src.replace(/<!--[\s\S]*?-->/g, '')
    const m = code.match(/<select[^>]*form\.http2[^>]*>/)
    expect(m, '未找到绑定 form.http2 的 select').toBeTruthy()
    expect(
      m![0],
      'http2 后端是 i64（0=禁用/1=旧版/2=新版），必须保留 v-model.number',
    ).toContain('v-model.number')
  })
})
