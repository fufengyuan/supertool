import { describe, it, expect } from 'vitest'

/**
 * 逐字符操作必须按**代码位**迭代，不能按 UTF-16 码元。
 *
 * ## 回归背景（2026-10-16 浏览器实测，本会话第 44、45 个缺陷）
 *
 * 五个地方都写了 `text.split('')`（或链式 `.split('')`），
 * 而 `String.prototype.split('')` 切的是 **UTF-16 码元**，
 * 非 BMP 字符（emoji 等）会被切成两个**孤立代理项**：
 *
 * ```text
 * Array.from('😀')  → ['😀']           ✅ 一个代码位
 * '😀'.split('')    → ['\ud83d','\ude00'] ← 两个孤立代理项
 * ```
 *
 * 实测后果（修复前）：
 *
 * | 操作 | 输入 | 修复前输出 | 应为 |
 * | :--- | :--- | :--- | :--- |
 * | 文本反转 | `abc😀` | `\ude00\ud83dcba`（**非法码位序列**） | `😀cba` |
 * | String → HTML 实体 | `😀` | `&#55357;&#56832;` | `&#128512;` |
 * | String → CSS 实体 | `😀` | `\d83d\de00` | `\1F600` |
 *
 * 其中 **HTML 实体的输出在规范里是非法的** —— `U+D800–U+DFFF` 不允许
 * 出现在 HTML 文档中，浏览器会把它替换成 U+FFFD，
 * 也就是说用户复制这个"实体"回去会变成乱码。
 *
 * 还有一个隐蔽的：`String → Unicode` 输出 `\ud83d\ude00` 是**正确的**
 * （JS 源码头上的代理对写法合法），所以**不能一刀切**地把所有
 * `split('')` 都改掉 —— 那会把这个本来对的地方改坏。
 * 同类陷阱在 `HexTool`（`atob` 输出逐字节）、`EncryptTool`（SM4 密钥
 * 按业务端语义逐字符）、`JwtTool`（`atob` 后 TextDecoder）也都是
 * **有意为之**，都不该动。
 *
 * 这正是本会话反复出现的那条：**先证伪自己，再下结论。**
 * 我第一版差点把所有 `.split('')` 全替换掉。
 */

const FILES = import.meta.glob('../tools/*.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

function of(name: string): string {
  const hit = Object.entries(FILES).find(([k]) => k.endsWith('/' + name))
  expect(hit, `读不到 ${name}`).toBeTruthy()
  return hit![1]
}

/** 剥掉行注释与块注释（断言只能看代码，不能看注释）。 */
function stripComments(code: string): string {
  return code
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n')
    .filter((l) => !l.trim().startsWith('//'))
    .join('\n')
}

describe('TextTool：逐字符操作按代码位', () => {
  const code = stripComments(of('TextTool.vue'))

  /** ★ 文本反转 / 交替大小写 / 反转大小写 都不得用 split('') */
  it('三个逐字符操作不得用 split(\'\')', () => {
    // 有效性：函数确实存在（否则下面找不到 split('') 是假通过）
    for (const fn of ['toAlternatingCase', 'toInverseCase', 'function reverseText', 'Array.from(t).reverse()']) {
      expect(code.includes(fn.split(' ')[0]), `应能找到 ${fn}`).toBe(true)
    }
    expect(
      code.includes(".split('')"),
      'TextTool 里不得再有 split(\'\') 逐字符迭代 —— 会把 emoji 拆成孤立代理项' +
        '（实测文本反转输出非法码位序列）。',
    ).toBe(false)
    expect(code.includes('Array.from(t)'), '应改用 Array.from 迭代码位').toBe(true)
  })
})

describe('UnicodeTool：实体转换按代码位', () => {
  const code = stripComments(of('UnicodeTool.vue'))

  /** ★ HTML / CSS 实体两处必须按代码位（实测曾输出非法的 &#55357;） */
  it('toHtmlEntity 与 toCssEntity 用 Array.from 迭代码位', () => {
    for (const fn of ['toHtmlEntity', 'toCssEntity']) {
      const i = code.indexOf(`function ${fn}`)
      expect(i, `未找到 ${fn}（改名了？检测器会失效）`).toBeGreaterThan(-1)
      const body = code.slice(i, i + 700)
      expect(
        body.includes('Array.from(inputText.value)'),
        `${fn} 必须用 Array.from 迭代码位 —— split('') 会把 emoji 变成孤立代理项，` +
          '而 U+D800–U+DFFF 在 HTML 里是非法码位（复制回去会变乱码）。',
      ).toBe(true)
    }
  })

  /** ★ 反向：String → Unicode **保留**代理对写法（那是合法的，别改坏） */
  it('toUnicodeEscape 仍按码元输出代理对（JS 里合法，不得改）', () => {
    const i = code.indexOf('function toUnicodeEscape')
    if (i < 0) {
      // 名字不同也不能就此放弃 —— 至少要证明"HTML/CSS 用了 Array.from"之外
      // 仍有一处按 charCodeAt(1) 处理代理对
      expect(
        code.includes('charCodeAt(1)'),
        '应保留按码元输出 \\ud83d\\ude00 的路径（JS 转义里合法）',
      ).toBe(true)
      return
    }
    const body = code.slice(i, i + 700)
    expect(
      body.includes('.split(') || body.includes('charCodeAt(1)'),
      'String → Unicode 保持码元级代理对输出（\\ud83d\\ude00 是合法的 JS 写法）',
    ).toBe(true)
  })
})

/**
 * 语义复刻：证明"split('') 与 Array.from 在非 BMP 上不同"，
 * 以及正确的实体输出长什么样（独立基准，不读被测实现）。
 */
describe('基准事实（不依赖被测代码）', () => {
  it('split(\'\') 切码元、Array.from 切代码位', () => {
    expect('😀'.split('')).toEqual(['\ud83d', '\ude00'])
    expect(Array.from('😀')).toEqual(['😀'])
    expect('😀'.codePointAt(0)).toBe(0x1f600)
    // 孤立代理项的 codePointAt 得到的是代理项本身 —— 这就是 bug 的机制
    expect('\ud83d'.codePointAt(0)).toBe(0xd83d)
  })

  it('正确的实体形式', () => {
    const cp = '😀'.codePointAt(0) as number
    expect('&#' + cp + ';').toBe('&#128512;')
    expect('\\' + cp.toString(16).toUpperCase().padStart(4, '0')).toBe('\\1F600')
    expect('中'.codePointAt(0)).toBe(20013)
  })
})
