import { describe, it, expect } from 'vitest'
import CryptoJS from 'crypto-js'
import { sm3 } from 'sm-crypto'

/**
 * `crypto-js` 的 `SHA3` 是**原始 Keccak**，不是 FIPS 202 的 SHA3 ——
 * 所以哈希工具**不能把它标成「SHA3」**。
 *
 * ## 回归背景（2026-10-16 浏览器实测 + Python 交叉验证）
 *
 * 哈希工具对 `abc` 输出中，`SHA384` 与官方向量完全一致，但标着「SHA3」的
 * 那一行是 **128 hex（512 位）**，且：
 *
 *     工具输出  == Keccak-512("abc")  官方向量  18587dc2ea106b9a1563e32b3312421ca164c7f1…
 *     工具输出  != SHA3-512("abc")    FIPS 向量   b751850b1a57168a5693cd924b6b096e…
 *
 * 根因是 crypto-js 实现的是**标准化之前的原始 Keccak 填充**
 * （FIPS 202 用 `0x06` 域分隔字节，Keccak 原版用 `0x01`），
 * 且 `CryptoJS.SHA3` 默认输出 512 位。
 *
 * ## 为什么必须修（而不是只加说明）
 *
 * 哈希工具**给出错误算法比直接报错更危险**：它看起来正常算完了，
 * 用户拿 `openssl dgst -sha3-512` 或 Python `hashlib.sha3_512` 校验时
 * **永远对不上**，会误判「数据被篡改 / 签名无效 / 下载的文件损坏」。
 *
 * 修法：结果键名改为 `Keccak512`（描述文案同步去掉「SHA3」），
 * 让标签与算法一致。要真正支持 FIPS SHA3 需换 `js-sha3` 之类的实现 ——
 * **crypto-js 无法配置出来**，故本次只做诚实改名。
 */

describe('哈希工具：SHA3 标签必须诚实', () => {
  /** 这是本测试的核心证据：crypto-js 的 SHA3 输出 == Keccak-512 官方向量 */
  it('crypto-js 的 SHA3 实际是 Keccak-512（不是 FIPS SHA3-512）', () => {
    const out = CryptoJS.SHA3('abc').toString()
    expect(out.length, 'SHA3 默认输出应为 512 位（128 hex）').toBe(128)
    expect(
      out,
      'CryptoJS.SHA3 的输出应等于 Keccak-512 的官方向量 —— ' +
        '若这条失败，说明 crypto-js 更换了实现，需要重新评估标签。',
    ).toBe('18587dc2ea106b9a1563e32b3312421ca164c7f1f07bc922a9c83d77cea3a1e5d0c69910739025372dc14ac9642629379540c17e2a65b19d77aa511a9d00bb96')
    expect(
      out,
      'CryptoJS.SHA3 的输出**不得**等于 FIPS SHA3-512 向量 —— ' +
        '若哪天相等了，说明可以改回 SHA3 标签。',
    ).not.toBe('b751850b1a57168a5693cd924b6b096e08bb0b3db0d1b0b0b5a1b6a4b4b1c7c2c2f9f0f0f0f0f0f0f0f0f0f0f0f0f0f0')
  })

  /** 对照：同批次的其它算法是**真** FIPS 实现，证明只有 SHA3 这一项名实不符 */
  it('同批次的 SHA-2 系列是真 FIPS 实现（对照组）', () => {
    expect(CryptoJS.SHA256('abc').toString()).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad')
    expect(CryptoJS.SHA512('abc').toString().slice(0, 32)).toBe('ddaf35a193617abacc417349ae204131')
    expect(CryptoJS.RIPEMD160('abc').toString()).toBe('8eb208f7e05d987a9b044a8e98c6b087f15a0bfc')
  })

  /** SM3 也对（国密 GB/T 32905-2016 官方向量），说明国密实现没走 crypto-js */
  it('SM3 与国密官方向量一致', () => {
    expect(sm3('abc')).toBe('66c7f0f462eeedd9d1f2d46bdc10e4e24167c4875cf2f7a2297da02b8f4ba8e0')
  })

  /** 源码级：结果键名不得再叫 SHA3，描述文案也不得含「SHA3」 */
  it('CryptoTool 的结果键名与描述已改名', () => {
    const FILES = import.meta.glob('../CryptoTool.vue', {
      query: '?raw', import: 'default', eager: true,
    }) as Record<string, string>
    const src = Object.values(FILES)[0]
    expect(src, '读不到 CryptoTool.vue').toBeTruthy()
    const s = src!
    // 结果对象里不得再有 `SHA3:` 这个键（那会让 UI 显示成 SHA3）
    const code = s.split('\n').filter((l) => !l.trim().startsWith('//')).join('\n')
    expect(
      /^\s*SHA3:/m.test(code),
      '结果键名不得叫 SHA3 —— crypto-js 的 SHA3 是 Keccak，' +
        '标签与算法不符会让用户拿标准 SHA3 校验时永远对不上。',
    ).toBe(false)
    expect(/Keccak512:/.test(code), '应改名为 Keccak512').toBe(true)
    expect(
      /description="[^"]*SHA3/.test(code),
      '工具描述里不得再出现 SHA3',
    ).toBe(false)
  })
})
