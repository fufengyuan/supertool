import { describe, it, expect } from 'vitest'
import { buildSignData } from '../toolUtils'

/**
 * OpenAPI 签名拼串必须**与 Java 端 TreeMap 语义一致**，且
 * **绝不能把嵌套对象静默强转**。
 *
 * ## 回归背景（2026-10-16 浏览器实测，本会话第 46 个缺陷）
 *
 * 原实现：
 *
 * ```text
 * return keys.map(k => `${k}=${params[k]}`).join('&')
 * ```
 *
 * 输入 `{"a":"z","b":{"x":1}}` 时，JS 模板字符串把对象强转成
 * **`[object Object]`**：
 *
 *     待签名串 → a=z&b=[object Object]
 *
 * 而 Java 端 TreeMap 里那个对象的 `toString()` 由**具体 JSON 库**决定
 * （Hutool/fastjson 给 `{"x":1}`、Jackson 可能带空格、
 * 嵌套 key 顺序还取决于服务端解析后用的容器类型）。
 * 两边不一致 → 签名必然验不过，
 * **但客户端这边显示的是"签名已生成"** —— 用户会去查密钥、查排序、
 * 查编码，永远查不到"对象被转成了 [object Object]"。
 *
 * 修法：**明确拒绝**嵌套结构并列出字段名，让用户先扁平化。
 * （验签方向不同：服务端 `data` 本身是 TreeMap，序列化有序可复现，
 * 所以那里对 `data` 走 `sortedJsonString` 是成立的 —— 不能一并禁掉。）
 *
 * ## 判据形式
 *
 * 签名串逐个精确断言；两个 MD5 期望值是**用 Python hashlib 独立算出**的
 * （不是从被测实现里抄的），所以"拼串 + UTF-8 + MD5"整条链路都被钉住。
 */

describe('buildSignData：TreeMap 语义', () => {
  /** ★ 基本：字典序 + 排除空串 */
  it('key 字典序、空字符串不参与', () => {
    expect(buildSignData({ z: '3', a: '1', empty: '', m: '2' })).toBe('a=1&m=2&z=3')
  })

  /** ★ 数字/中文按 Java 的 String.valueOf 口径 */
  it('数字与中文', () => {
    expect(buildSignData({ amt: 10, name: '张三', n: 1.5 })).toBe('amt=10&n=1.5&name=张三')
  })

  /** 0 / false 是**有效值**（只有 null/undefined/'' 被排除） */
  it('0 与 false 参与签名，null/undefined/空串不参与', () => {
    expect(buildSignData({ t: true, f: false, zero: 0, emptyStr: '', nil: null, un: undefined }))
      .toBe('f=false&t=true&zero=0')
  })

  /** ★★ 核心回归：嵌套对象必须拒绝，不能产出 [object Object] */
  it('嵌套对象被拒绝而不是静默强转', () => {
    expect(() => buildSignData({ a: 'z', b: { x: 1 } })).toThrow()
    let msg = ''
    try {buildSignData({ a: 'z', b: { x: 1 } })} catch (e: any) {msg = String(e.message)}
    expect(msg, '必须说明是哪个字段').toContain('b')
    expect(msg).toContain('嵌套')
    // 绝不能仍然产出 [object Object]
    expect(msg).not.toMatch(/^a=z&b=\[object Object\]$/)
  })

  /** ★ 数组值同样拒绝 */
  it('数组值被拒绝', () => {
    expect(() => buildSignData({ list: [1, 2] })).toThrow(/嵌套/)
  })

  /** 多层嵌套也要抓到 */
  it('深层嵌套同样拒绝', () => {
    expect(() => buildSignData({ a: 'x', b: { c: { d: 1 } } })).toThrow(/b/)
  })

  /** 全空对象 → 空串（不抛） */
  it('空参数', () => {
    expect(buildSignData({})).toBe('')
  })

  /**
   * ★★ 端到端钉住：拼串 + "&key=" → MD5 必须等于 **Python hashlib 独立算出**的值
   *   （在浏览器里实测同输入得到同结果后，把十六进制串硬编码进这里）。
   *   这条把「拼串 → UTF-8 → MD5」整条链路一起钉住：
   *   若有人改动拼串规则、或 CryptoJS 换版本行为漂移，这里会红。
   *   注：不能用 crypto.subtle.digest('MD5') —— Web Crypto **不支持 MD5**。
   */
  it('独立算出的签名值（Python hashlib 基准）', async () => {
    const { default: CryptoJS } = await import('crypto-js')
    const vectors: Array<[Record<string, unknown>, string, string, string]> = [
      [{ z: '3', a: '1', empty: '', m: '2' }, 'testkey123',
        'a=1&m=2&z=3&key=testkey123', 'd0e6d9104334790d39d894da172ce0fc'],
      [{ amt: 10, name: '张三', n: 1.5 }, 'k1',
        'amt=10&n=1.5&name=张三&key=k1', '83ce969b54d2d2f28733aa13bd1cd666'],
    ]
    for (const [params, key, wantFull, wantMd5] of vectors) {
      const signData = buildSignData(params)
      const full = `${signData}&key=${key}`
      expect(full, '待签串必须与浏览器实测一致').toBe(wantFull)
      // 与 Python 独立基准比对（CryptoJS 是工具同款实现，基准来自 hashlib）
      const got = CryptoJS.MD5(full).toString()
      expect(got, `MD5(${full}) 应等于 hashlib 独立结果`).toBe(wantMd5)
    }
  })
})
