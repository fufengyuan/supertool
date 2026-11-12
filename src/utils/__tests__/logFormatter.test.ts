import { describe, it, expect, beforeEach } from 'vitest'
import { formatLogLine, clearLogFormatCache } from '../logFormatter'

describe('日志行着色', () => {
  beforeEach(() => clearLogFormatCache())

  it('时间戳 / 级别 / 线程 / Logger / 键名 / UUID / URL / IP 分别着色', () => {
    const html = formatLogLine(
      '2026-11-06 10:11:37 [tomcat-handler-1866] INFO c.e.a.j.s.aspect.ControllerLogAspect - ' +
      '[(0123456789abcdef0123456789abcdef)] IP: 203.0.113.10 URL: http://api.example.com/a HTTP_METHOD: GET',
    )
    expect(html).toContain('<span class="log-ts">2026-11-06 10:11:37</span>')
    expect(html).toContain('log-level log-level-info">INFO')
    expect(html).toContain('log-thread">[tomcat-handler-1866]')
    expect(html).toContain('log-logger">c.e.a.j.s.aspect.ControllerLogAspect')
    expect(html).toContain('<span class="log-key">HTTP_METHOD</span>')
    expect(html).toContain('log-id">0123456789abcdef0123456789abcdef')
    expect(html).toContain('log-url">http://api.example.com/a')
    expect(html).toContain('log-ip">203.0.113.10')
  })

  it('错误级别映射到 error 样式（WARNING 归一为 warn）', () => {
    expect(formatLogLine('ERROR something failed')).toContain('log-level-error')
    expect(formatLogLine('WARNING low disk')).toContain('log-level-warn')
  })

  it('HTML 被转义，不能注入标签', () => {
    const html = formatLogLine('<img src=x onerror="alert(1)">')
    expect(html).not.toContain('<img')
    expect(html).toContain('&lt;img')
  })

  it('关键字高亮为 <mark>，且不影响其它 token', () => {
    const html = formatLogLine('2026-11-06 10:11:37 INFO timeout while calling', 'timeout')
    expect(html).toContain('<mark class="log-mark">timeout</mark>')
    expect(html).toContain('log-level-info')
  })

  it('ANSI 日志走 ansi-to-html，且不残留 ESC 字符', () => {
    const html = formatLogLine('\u001b[31mERROR\u001b[0m 红色错误')
    expect(html).toContain('ERROR')
    expect(html).not.toContain('\u001b')
    expect(html).toMatch(/style="color:/)
  })

  it('相同输入命中缓存（返回同一字符串）', () => {
    const a = formatLogLine('INFO cached line')
    const b = formatLogLine('INFO cached line')
    expect(b).toBe(a)
  })
})
