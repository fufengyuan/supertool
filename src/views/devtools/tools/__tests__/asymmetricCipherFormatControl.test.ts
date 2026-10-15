import { describe, it, expect } from 'vitest'

/**
 * 非对称（SM2/RSA）**解密**时也必须能看到并切换「密文格式」。
 *
 * ## 回归背景（2026-10-16 浏览器实测，我自己就是受害者）
 *
 * 模板里下拉的渲染条件原先是：
 *
 *     v-if="mode === 'encrypt' || !isAsymmetric"
 *
 * 于是 **SM2/RSA 解密**这个组合下 `v-if` 为 false → 下拉**消失**。
 * 但解密分支照样读 `cipherFormat.value` 来决定怎么解析输入：
 *
 *     processSM2Internal: cipherFormat.value === 'hex' ? 按 hex : 按 base64
 *     processSymmetric  : parseBytes(inputText.value, cipherFormat.value)
 *
 * 结果：一个**真正决定解析方式的值被藏起来、用户无法查看也无法修改**，
 * 它沿用上一次加密时留下的状态。实测表现 —— 工具自己输出的 hex 密文，
 * 切到解密粘回去就失败，而占位符还写着「（base64）」，完全无从下手。
 *
 * 同时占位符原先对非对称解密**写死** "（base64）"，
 * 与用户实际所选格式不符（对称分支反而是动态的），属第二处误导。
 */

const FILES = import.meta.glob('../*.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.entries(FILES).find(([k]) => k.endsWith('/EncryptTool.vue'))?.[1]

describe('非对称解密的密文格式控件', () => {
  it('读到 EncryptTool.vue', () => {
    expect(src, '读不到 EncryptTool.vue').toBeTruthy()
  })

  /** ★ 核心：下拉不得再按 mode/对称性隐藏 */
  it('密文格式下拉不再有 v-if 条件', () => {
    const s = src!
    // ⚠️ 必须先剥 HTML 注释与行注释：我在源码里写了**引用旧代码的解释性注释**
    //   （「原先写 `v-if="mode === 'encrypt' || !isAsymmetric"`」），
    //   不剥注释会让断言命中注释而恒失败 —— 本会话第 7 次同类。
    // 整块剥离 HTML 注释（多行 `<!-- … -->` 的**中间行**不以 `<!--` 开头，
    // 只按行首过滤会漏掉 → 我第一版就这么漏了，断言仍命中注释里的旧代码）
    const code = s
      .replace(/<!--[\s\S]*?-->/g, ' ')
      .split('\n')
      .filter((l) => !l.trim().startsWith('//') && !l.trim().startsWith('*'))
      .join('\n')
    expect(
      code.includes('v-if="mode === \'encrypt\' || !isAsymmetric"'),
      '不得在非对称解密时隐藏「密文格式」下拉 —— ' +
        '解密分支照样按 cipherFormat 解析，藏起来等于让用户对一个' +
        '决定成败的开关失明（实测：工具自己的 hex 密文切解密后粘回去直接失败）。',
    ).toBe(false)
    // 该下拉必须存在
    expect(
      /v-model="cipherFormat"/.test(s),
      'cipherFormat 下拉必须存在',
    ).toBe(true)
  })

  /** 占位符必须说真话：跟随 cipherFormat */
  it('非对称解密的占位符跟随真实格式', () => {
    const s = src!
    // 整块剥离 HTML 注释（多行 `<!-- … -->` 的**中间行**不以 `<!--` 开头，
    // 只按行首过滤会漏掉 → 我第一版就这么漏了，断言仍命中注释里的旧代码）
    const code = s
      .replace(/<!--[\s\S]*?-->/g, ' ')
      .split('\n')
      .filter((l) => !l.trim().startsWith('//') && !l.trim().startsWith('*'))
      .join('\n')
    expect(
      code.includes("'输入要解密的文本（base64）...'"),
      '占位符不得写死 base64 —— 用户选 hex 时会被误导（对称分支本来就是动态的）。',
    ).toBe(false)
    expect(
      /ctFmt[\s\S]{0,80}输入要解密的密文/.test(code) || /输入要解密的密文\(\$\{ctFmt\}\)/.test(code),
      '非对称解密占位符应按 cipherFormat 动态生成',
    ).toBe(true)
  })

  /** 加密侧仍应说明 UTF-8-only（那是真实的限制，由 checkAsymmetricPlainFormat 强制） */
  it('非对称加密的 UTF-8 限制说明保持不变', () => {
    expect(
      src!.includes('输入要加密的文本（仅支持 UTF-8）'),
      '非对称加密明文确实只支持 UTF-8（checkAsymmetricPlainFormat 会拒绝其它格式），' +
        '这句提示是准确的，不应被本次修复改掉。',
    ).toBe(true)
  })
})
