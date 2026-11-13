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

  it('识别 JSON 载荷并区分 key/string/number/boolean', () => {
    const html = formatLogLine('2026-11-06 10:11:37 INFO response {"code":0,"ok":true,"msg":"done"}')
    expect(html).toContain('log-level-info')
    expect(html).toContain('<span class="log-json-key">&quot;code&quot;</span>')
    expect(html).toContain('<span class="log-json-number">0</span>')
    expect(html).toContain('<span class="log-json-literal">true</span>')
    expect(html).toContain('<span class="log-json-string">&quot;done&quot;</span>')
    expect(html).toContain('log-json-punct')
  })

  it('纯 JSON 数组也能识别', () => {
    const html = formatLogLine('[{"id":1},{"id":2}]')
    expect(html).toContain('log-json-key')
    expect(html).toContain('log-json-number')
  })

  it('非法 JSON 不误判', () => {
    const html = formatLogLine('payload {not json} end')
    expect(html).not.toContain('log-json-')
  })

  it('识别 XML 标签/属性/属性值', () => {
    const html = formatLogLine('INFO <bean id="x"><property name="p" value="v"/></bean>')
    expect(html).toContain('<span class="log-xml-tag">bean</span>')
    expect(html).toContain('<span class="log-xml-attr">id</span>')
    expect(html).toContain('<span class="log-xml-string">&quot;x&quot;</span>')
    expect(html).toContain('<span class="log-xml-tag">property</span>')
    expect(html).toContain('log-level-info')
  })

  it('识别 SQL 关键字/字符串/数字/注释', () => {
    const html = formatLogLine("SELECT id, name FROM users WHERE id = 1 AND name = 'a' -- note")
    expect(html).toContain('<span class="log-sql-keyword">SELECT</span>')
    expect(html).toContain('<span class="log-sql-keyword">FROM</span>')
    expect(html).toContain('<span class="log-sql-string">&#39;a&#39;</span>')
    expect(html).toContain('<span class="log-sql-number">1</span>')
    expect(html).toContain('<span class="log-sql-comment">-- note</span>')
  })

  it('普通英文句子不被误判为 SQL', () => {
    const html = formatLogLine('INFO message from remote server about update')
    expect(html).not.toContain('log-sql-')
  })

  it('相同输入命中缓存（返回同一字符串）', () => {
    const a = formatLogLine('INFO cached line')
    const b = formatLogLine('INFO cached line')
    expect(b).toBe(a)
  })
})
