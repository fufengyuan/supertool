import { describe, it, expect } from 'vitest'

/**
 * 告警的「服务探测 / 资源到期」表单必须校验必填项。
 *
 * ## 回归背景（2026-10-16 浏览器实测）
 *
 * 在 告警 → 新增服务 里**不填名称**（我当时误把名称填进了搜索框），
 * 直接点保存，结果：
 *
 *     toast: 服务已添加            ← 报告成功
 *     列表:  名称列全空白，只剩
 *            `127.0.0.1:1510 60s 5s 3次 未检测`
 *     数据库: { name: '', host: '127.0.0.1', port: 1510, … }
 *
 * 用户面对一条**没有名字**的监控项，只能靠主机端口猜它是干什么的。
 *
 * 根因是**两端都没有校验**：
 *   · 前端 `saveService()` 直接把 `serviceForm.name` 发出去；
 *   · 后端 `add_alert_service` 只做 `INSERT`（`core/src/db/alert.rs`）。
 *
 * 后端是纯透传，所以**必须在前端拦** —— 拦在数据离开界面之前。
 * 「资源到期」的 `saveResource()` 有同样的问题（一并修）。
 *
 * ## 为什么顺带校验端口
 *
 * `port` 是 `type="number"` 输入框，清空后值是 `''` → `Number('')` 是 0，
 * 会落库成"探测 0 端口"这种永远失败的项。顺手把范围也校验了。
 */

const FILES = import.meta.glob('../*.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.entries(FILES).find(([k]) => k.endsWith('/AlertView.vue'))?.[1]

/** 取某个函数的体（从声明到下一个顶层 function 之前） */
function bodyOf(name: string): string {
  const s = src!
  const i = s.indexOf(`async function ${name}(`)
  expect(i, `未找到 ${name}`).toBeGreaterThan(-1)
  const rest = s.slice(i + 1)
  const nxt = rest.search(/\n(?:async )?function /)
  return s.slice(i, nxt < 0 ? s.length : i + 1 + nxt)
}

describe('告警表单必填校验', () => {
  it('读到 AlertView.vue', () => {
    expect(src, '读不到 AlertView.vue').toBeTruthy()
  })

  /** ★ 服务：name / host / port 都要拦，且**必须在发请求之前** */
  it('saveService 在调用后端前校验 name / host / port', () => {
    const code = bodyOf('saveService')
      .split('\n')
      .filter((l) => !l.trim().startsWith('//'))
      .join('\n')

    for (const label of ['请填写服务名称', '请填写探测目标', '端口需为']) {
      expect(code.includes(label), `saveService 缺少校验：${label}`).toBe(true)
    }
    // 校验必须早于 addAlertService / updateAlertService
    const firstGuard = Math.min(
      ...['请填写服务名称', '请填写探测目标', '端口需为'].map((x) => code.indexOf(x)),
    )
    const callAt = Math.min(
      code.indexOf('addAlertService') >= 0 ? code.indexOf('addAlertService') : Infinity,
      code.indexOf('updateAlertService') >= 0 ? code.indexOf('updateAlertService') : Infinity,
    )
    expect(
      firstGuard < callAt,
      '校验必须在发请求之前 —— 后端不校验，发出去就落库了。',
    ).toBe(true)
    // 且必须 serviceSaving 置位之前就 return（否则弹窗状态卡在保存中）
    expect(
      code.indexOf('请填写服务名称') < code.indexOf('serviceSaving.value = true'),
      '校验应早于 serviceSaving 置位 —— 否则失败时按钮卡在"保存中"。',
    ).toBe(true)
  })

  /** 保存的是 trim 后的值（防"看起来填了其实是空格"） */
  it('保存的是 trim 后的值，不是原始输入', () => {
    const code = bodyOf('saveService')
      .split('\n')
      .filter((l) => !l.trim().startsWith('//'))
      .join('\n')
    expect(
      /const name = \(serviceForm\.name \?\? ''\)\.trim\(\)/.test(code),
      'name 应 trim 后校验 —— 只填空格不该算通过。',
    ).toBe(true)
    expect(
      /const host = \(serviceForm\.host \?\? ''\)\.trim\(\)/.test(code),
      'host 同理',
    ).toBe(true)
    // data 里必须用校验后的值
    expect(
      /const data = \{\s*name,\s*host,\s*port,/.test(code),
      '提交给后端的应是 trim 后的 name/host，而非 serviceForm 原值',
    ).toBe(true)
  })

  /** ★ 反向：资源表单也不能漏 */
  it('saveResource 也校验 name', () => {
    const code = bodyOf('saveResource')
      .split('\n')
      .filter((l) => !l.trim().startsWith('//'))
      .join('\n')
    expect(
      code.includes('请填写资源名称'),
      '「资源到期」同样不能保存空名称（后端也不校验）。',
    ).toBe(true)
    expect(
      code.indexOf('请填写资源名称') < code.indexOf('resourceSaving.value = true'),
      '校验应早于 resourceSaving 置位',
    ).toBe(true)
  })
})
