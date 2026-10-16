import { useToast } from '@/composables/useToast'

/* ─── Clipboard ─── */
export async function copyText(text: string, toast: ReturnType<typeof useToast>, msg = '已复制到剪贴板') {
  try {
    await navigator.clipboard.writeText(text)
    toast.success(msg)
  } catch {
    const ta = document.createElement('textarea')
    ta.value = text
    document.body.appendChild(ta)
    ta.select()
    document.execCommand('copy')
    document.body.removeChild(ta)
    toast.success(msg)
  }
}

/* ─── Download File ─── */
export function downloadFile(content: string, filename: string, mime = 'text/plain') {
  const blob = new Blob([content], { type: mime })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = filename
  a.click()
  URL.revokeObjectURL(url)
}

/* ─── File Read ─── */
export function readFileAsText(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(reader.result as string)
    reader.onerror = reject
    reader.readAsText(file)
  })
}

export function readFileAsArrayBuffer(file: File): Promise<ArrayBuffer> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(reader.result as ArrayBuffer)
    reader.onerror = reject
    reader.readAsArrayBuffer(file)
  })
}

/* ─── Base Conversion (2-64) ─── */
// i < 10 用数字 '0'-'9'；i >= 10 从此表取值：A-Z(10-35) → a-z(36-61) → +(62) → /(63)
const BASE64_CHARS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz+/'

export function baseConvert(numStr: string, fromBase: number, toBase: number): string {
  if (fromBase < 2 || fromBase > 64 || toBase < 2 || toBase > 64) {return '错误: 支持 2-64 进制'}
  
  // Normalize input
  const normalized = numStr.trim()
  if (!normalized) {return ''}

  // ⚠️ 两个缺陷（2026-10-16 浏览器实测 + 可执行证据）都在原 ≤36 分支里：
  //
  //     bigInt = BigInt(parseInt(normalized, fromBase))
  //
  // 1. **精度静默丢失**：`parseInt('9007199254740993', 10)` 先得到
  //    number `9007199254740992`（2^53+1 不可表示），再 BigInt() 已救不回
  //    —— 用户输入的数被悄悄改掉。而 base > 36 的分支一直走纯 BigInt，
  //    同一函数里两套实现精度不一致。
  // 2. **尾部垃圾被忽略**：`parseInt('255xyz', 10)` 返回 `255`，
  //    非法输入被当合法。
  //
  // 现在**全部进制统一走 customParseBigInt**（逐字符建表校验 + 纯 BigInt），
  // 并显式处理符号 —— 顺带修掉 base > 36 无法输入负数的不对称。
  // 注意这只收紧了两类确实错误的输入（超精度数、垃圾字符），
  // 不会影响任何合法输入（'0x' 前缀这类原本就是"垃圾被吞"的形态）。
  let negative = false
  let digits = normalized
  if (digits[0] === '-') {negative = true; digits = digits.slice(1)}
  else if (digits[0] === '+') {digits = digits.slice(1)}
  if (!digits) {return '错误: 无效的输入'}

  let bigInt: bigint
  try {
    bigInt = customParseBigInt(digits, fromBase)
  } catch {
    return '错误: 无效的输入'
  }
  if (negative) {bigInt = -bigInt}

  // Convert to target base
  if (toBase <= 36) {
    return bigInt.toString(toBase).toUpperCase()
  } else {
    // customToString 只处理非负值（传负数会返回空串）→ 取绝对值再补符号
    return negative ? '-' + customToString(-bigInt, toBase) : customToString(bigInt, toBase)
  }
}

function customParseBigInt(str: string, base: number): bigint {
  let result = 0n
  const charMap = new Map<string, number>()
  for (let i = 0; i < base; i++) {
    const char = i < 10 ? String(i) : BASE64_CHARS[i - 10]
    charMap.set(char, i)
    charMap.set(char.toLowerCase(), i)
  }
  
  for (const char of str) {
    const val = charMap.get(char)
    if (val === undefined) {throw new Error('Invalid character')}
    result = result * BigInt(base) + BigInt(val)
  }
  return result
}

function customToString(num: bigint, base: number): string {
  if (num === 0n) {return '0'}
  
  const charMap = []
  for (let i = 0; i < base; i++) {
    charMap.push(i < 10 ? String(i) : BASE64_CHARS[i - 10])
  }
  
  let result = ''
  let n = num
  while (n > 0n) {
    result = charMap[Number(n % BigInt(base))] + result
    n = n / BigInt(base)
  }
  return result
}

/* ─── Note: toolStyles removed ───
 * Styles are now defined directly in each component's <style scoped> block.
 * Previously, v-bind: toolStyles caused postcss parsing errors (ENOENT on data:text/css).
 */

/* ─── 报文格式化 ─── */
/** 工具页支持的报文格式；auto 表示按内容自动识别 */
export type TextFormat = 'auto' | 'json' | 'xml' | 'query' | 'text'

export const FORMAT_OPTIONS: { value: TextFormat; label: string }[] = [
  { value: 'auto', label: '自动识别' },
  { value: 'json', label: 'JSON' },
  { value: 'xml', label: 'XML' },
  { value: 'query', label: 'Query/表单' },
  { value: 'text', label: '纯文本' },
]

/** 自动识别报文格式：JSON / XML / Query(URL 查询串或 k=v& 表单) / 纯文本 */
export function detectFormat(text: string): Exclude<TextFormat, 'auto'> {
  const s = text.trim()
  if (!s) {return 'text'}
  if (s.startsWith('{') || s.startsWith('[')) {
    try {
      JSON.parse(s)
      return 'json'
    } catch {/* 长得像 JSON 但解析失败，继续按其他格式判断 */}
  }
  if (s.startsWith('<')) {return 'xml'}
  // a=1&b=2 表单串 / URL 查询串：每组都是 k=v，且至少一组的值非空
  // （避免把 base64 结尾的 "abc=" 这类纯文本误判成表单串）
  if (s.includes('=') && !/\s/.test(s) && !s.includes('{') && !s.includes('<')) {
    const pairs = s.split('&')
    if (pairs.every(p => /^[^=]+=/.test(p)) && pairs.some(p => p.slice(p.indexOf('=') + 1) !== '')) {
      return 'query'
    }
  }
  return 'text'
}

function decodeSafe(v: string): string {
  try {
    return decodeURIComponent(v.replace(/\+/g, ' '))
  } catch {
    return v
  }
}

/** 简易 XML 缩进（不引入额外依赖）：按标签换行 + 两空格缩进 */
function formatXml(raw: string): string {
  const oneLine = raw.replace(/>\s*</g, '><').trim()
  const reg = /(>)(<)(\/*)/g
  const xmlStr = oneLine.replace(reg, '$1\n$2$3')
  let pad = 0
  return xmlStr
    .split('\n')
    .map((line) => {
      let indent = 0
      if (/^<\/\w/.test(line)) {
        if (pad !== 0) {pad -= 1}
      } else if (/^<\w[^>]*[^/]>.*$/.test(line) && !/<\/\w[^>]*>$/.test(line)) {
        indent = 1
      }
      const out = '  '.repeat(pad) + line
      pad += indent
      return out
    })
    .join('\n')
}

/** 查询串/表单串：每项一行，值做 URL 解码；完整 URL 只取 ? 之后的部分 */
function formatQuery(raw: string): string {
  const s = raw.trim()
  const q = s.includes('?') ? s.slice(s.indexOf('?') + 1) : s
  return q
    .split('&')
    .filter(kv => kv.length > 0)
    .map((kv) => {
      const i = kv.indexOf('=')
      if (i < 0) {return decodeSafe(kv)}
      return `${decodeSafe(kv.slice(0, i))} = ${decodeSafe(kv.slice(i + 1))}`
    })
    .join('\n')
}

/**
 * 格式化报文。pretty=true 美化（缩进/换行），false 压缩成单行。
 * 解析失败时抛错，由调用方决定提示或原样展示。
 */
export function formatText(text: string, format: TextFormat = 'auto', pretty = true): string {
  const raw = text ?? ''
  const fmt = format === 'auto' ? detectFormat(raw) : format
  switch (fmt) {
    case 'json': {
      const obj = JSON.parse(raw.trim())
      return pretty ? JSON.stringify(obj, null, 2) : JSON.stringify(obj)
    }
    case 'xml':
      return pretty ? formatXml(raw) : raw.replace(/>\s*</g, '><').trim()
    case 'query':
      // 压缩时要去掉美化时加的 " = " 两侧空格，否则拼回去不是合法查询串
      return pretty
        ? formatQuery(raw)
        : raw.trim().replace(/\s*\n\s*/g, '&').replace(/\s*=\s*/g, '=')
    default:
      return pretty ? raw : raw.replace(/\s*\n\s*/g, '')
  }
}

/* ─── JsonPath ─── */

/**
 * 把 JsonPath 切成片段，**保留 `..`（递归下降）标记**。
 *
 * ## 为什么不能用普通 split
 *
 * `JsonTool.vue` 原实现是 `path.split(/(?<!\.)\./)` —— 该正则的负向后视
 * 「不匹配前面是点的点」，于是 `$..price` 被切成 `[".price"]`（只剩一个点），
 * 而下游判断 `part.startsWith('..')` **永远为假** →
 * 整个「递归下降」分支从未执行过。
 *
 * 2026-10-16 浏览器实测：`$..price`、`$..author`、`$..x` 恒返回空，
 * 而 `$..author` / `$..price` 正是**这个工具自己的速查列表里的示例** ——
 * 用户点示例没结果，界面上还不报错。
 *
 * ## 为什么要逐字符扫描
 *
 * 两个约束同时存在：
 *   · `..` 必须与紧随的键名**合并**成 `..key`；
 *   · **`[ ]` 内的点不算分隔符**（`$.list[0].x` 中 `list[0]` 是一整段）。
 * 单靠正则很难同时满足（本会话第一版用 split+reduce 修补，
 * 实测把 `$.store.book[*].author` 错切成一段、`$..a.b` 也切错），
 * 所以这里用显式扫描。
 */
export function splitJsonPath(path: string): string[] {
  const s = path.replace(/^\$/, '')
  const parts: string[] = []
  let i = 0
  while (i < s.length) {
    if (s[i] === '.') {
      const recursive = s[i + 1] === '.'
      i += recursive ? 2 : 1
      let j = i
      let depth = 0
      while (j < s.length) {
        const c = s[j]
        if (c === '[') { depth++ } else if (c === ']') { depth-- } else if (c === '.' && depth === 0) { break }
        j++
      }
      parts.push((recursive ? '..' : '') + s.slice(i, j))
      i = j
    } else {
      i++
    }
  }
  return parts.filter((p) => p !== '')
}

/* ─── 序列化转换：纯解析器（从 SerialTool.vue 移出以便直接测试）─── */

export function simpleXmlParse(xml: string): any {
  /**
   * 返回**某个标签的内容**（值或子对象），**不含标签名本身**。
   *
   * ⚠️ 原先没有这个函数：子节点走的是 `parseNode('<a>1</a>')`，
   * 而 `parseNode` 的返回值**已经带上了标签名**（`{a:"1"}`），
   * 调用方又把它塞进 `children['a']` → 于是每层都多包一次标签名：
   *
   *     <root><a>1</a></root>          →  {"root":{"a":{"a":"1"}}}      应为 {"root":{"a":"1"}}
   *     <root><c><d>true</d></c></root> →  {"root":{"c":{"c":{"d":{"d":"true"}}}}}
   *
   * 实测后果：**JSON → XML → JSON 往返不一致**
   * （`{"list":[1,2],"name":"x"}` 回来变成
   *  `{"root":{"list":[{"list":"1"},{"list":"2"}],"name":{"name":"x"}}}`），
   *  而这个工具就宣传「双向互转」。
   *
   * 现在只有最外层包一次标签名，子层由父级决定键。
   */
  function parseInner(content: string): any {
    if (!content.includes('<')) {return content}
    const children: any = {}
    let remaining = content
    while (remaining.trim()) {
      const tagMatch = remaining.match(/<(\w+)(\s[^>]*)?>([\s\S]*?)<\/\1>/) || remaining.match(/<(\w+)(\s[^>]*)?\/>/)
      if (!tagMatch) {break}

      const childName = tagMatch[1]
      const childValue = tagMatch[3] !== undefined ? parseInner(tagMatch[3].trim()) : null

      if (children[childName] !== undefined) {
        if (!Array.isArray(children[childName])) {
          children[childName] = [children[childName]]
        }
        children[childName].push(childValue)
      } else {
        children[childName] = childValue
      }

      remaining = remaining.slice(tagMatch[0].length).trim()
    }
    return children
  }

  function parseNode(str: string): any {
    // Remove XML declaration and comments
    str = str.replace(/<\?xml[^?]*\?>/g, '').replace(/<!--[\s\S]*?-->/g, '')

    // Find root tag
    const rootMatch = str.match(/<(\w+)(\s[^>]*)?>([\s\S]*)<\/\1>/)
    if (!rootMatch) {
      // Try self-closing
      const selfMatch = str.match(/<(\w+)\s*\/>/)
      if (selfMatch) {return { [selfMatch[1]]: null }}
      return str.trim()
    }

    // 只有最外层包一次标签名
    return { [rootMatch[1]]: parseInner(rootMatch[3].trim()) }
  }

  return parseNode(xml)
}

export function phpUnserialize(str: string): any {
  let pos = 0

  function parse(): any {
    if (pos >= str.length) {return null}

    const type = str[pos]
    pos += 2 // skip type and colon

    switch (type) {
      case 'N':
        pos++ // skip semicolon
        return null
      case 'b': {
        const val = str[pos] === '1'
        pos += 2
        return val
      }
      case 'i': {
        const end = str.indexOf(';', pos)
        const val = parseInt(str.substring(pos, end))
        pos = end + 1
        return val
      }
      case 'd': {
        const end = str.indexOf(';', pos)
        const val = parseFloat(str.substring(pos, end))
        pos = end + 1
        return val
      }
      case 's': {
        const lenEnd = str.indexOf(':', pos)
        const len = parseInt(str.substring(pos, lenEnd))
        pos = lenEnd + 2 // skip : and "
        const val = str.substring(pos, pos + len)
        pos += len + 2 // skip string and closing " and ;
        return val
      }
      case 'a': {
        const lenEnd = str.indexOf(':', pos)
        const len = parseInt(str.substring(pos, lenEnd))
        pos = lenEnd + 2 // skip : and {
        // 先把键值对**原样收集**，最后再决定是数组还是对象。
        //
        // ⚠️ 原实现在循环里试图「发现 i:0 / i:1… 就把 result 变成数组」，
        // 但用的是 `Object.assign(result, [])` —— 对普通对象来说这是**空操作**
        // （空数组没有自有可枚举属性），`result` 永远还是对象，
        // 于是 `Array.isArray(result)` 恒为 false，
        // **PHP 列表被转成字符串键对象**：
        //
        //     a:1:{i:0;s:1:\"x\";}  →  {\"0\":\"x\"}      应为 [\"x\"]
        //
        // 后果：`JSON → PHP Serialize → JSON` 往返时数组全部变形
        //（`{\"b\":[1,2]}` 回来变成 `{\"b\":{\"0\":1,\"1\":2}}`），
        // 而同一工具里的 Properties → JSON 却能正确产出数组 —— 行为不一致。
        //
        // 规则与 PHP `json_encode` 一致：键恰为 0..n-1 的连续整数 → 数组，
        // 否则 → 对象（稀疏整键如 i:3/i:7 保持对象，符合 PHP 行为）。
        const entries: Array<[unknown, unknown]> = []
        for (let i = 0; i < len; i++) {
          const key = parse()
          const value = parse()
          entries.push([key, value])
        }
        pos++ // skip }
        const isList = entries.every(([k], i) => typeof k === 'number' && k === i)
        if (isList) {return entries.map(([, v]) => v)}
        const obj: any = {}
        for (const [k, v] of entries) {obj[String(k)] = v}
        return obj
      }
      default:
        throw new Error(`Unknown serialize type: ${type}`)
    }
  }

  return parse()
}

/* ─── 原码 / 反码 / 补码（纯计算，从 ComplementTool.vue 移出以便直接测试）─── */

export interface ComplementResult {
  original: string
  inverse: string
  complement: string
  hex: string
  oct: string
  unsigned: string
}

export function computeComplement(value: number, bits: number): ComplementResult | string {
  const maxVal = Math.pow(2, bits - 1) - 1
  const minVal = -Math.pow(2, bits - 1)

  if (value > maxVal || value < minVal) {
    return `超出 ${bits} 位有符号整数范围 [${minVal}, ${maxVal}]`
  }

  if (!Number.isInteger(value)) {
    return '请输入整数'
  }

  // For small bit widths, use BigInt to avoid precision issues
  const isNegative = value < 0
  const absVal = Math.abs(value)

  // Calculate unsigned representation for the complement
  let unsignedVal: number
  if (isNegative) {
    unsignedVal = Math.pow(2, bits) - absVal
  } else {
    unsignedVal = value
  }

  // For 64-bit, we need to be careful with JavaScript number precision
  // Use BigInt for the full calculation
  const bigBits = BigInt(bits)
  const bigAbsVal = BigInt(absVal)
  const bigTwo = BigInt(2)
  const bigPow2 = bigTwo ** bigBits

  // 原码 / 反码的可表示范围与补码**不同**（2026-10-16 浏览器实测修复）。
  //
  // 上面的范围检查用的是**补码**范围 [-2^(bits-1), 2^(bits-1)-1]，
  // 对补码是对的；但**原码与反码**是「符号位 + 数值位」，
  // 数值位只有 bits-1 位，所以它们的可表示范围是 **[-127, 127]**（8 位时）。
  //
  // 原实现直接 `'1' + absVal.toString(2).padStart(bits - 1, '0')`：
  // 传 -128 时 `absVal = 128`，它的二进制**本身就有 8 位**，
  // `padStart(7)` 不会截断 → 拼出 **9 位**串：
  //
  //     8 位原码  →  110000000   ← 9 位，且根本不是任何合法编码
  //     8 位反码  →  101111111   ← 同上
  //     8 位补码  →  10000000    ← 正确（补码确实能表示 -128）
  //
  // 用户在一个标着「8 位」的工具里拿到 9 位结果，会当成自己理解错了。
  // 现在给明确说明，而不是产出错误位串。
  const origMin = -(2 ** (bits - 1) - 1)   // 原码/反码可表示的负值下限
  const notRepresentable = isNegative && absVal > 2 ** (bits - 1) - 1
  const naText = `不可表示（${bits} 位原码/反码范围 [${origMin}, ${2 ** (bits - 1) - 1}]，仅补码支持 ${-(2 ** (bits - 1))}）`

  // Original code (原码): sign bit + magnitude
  let original = ''
  if (notRepresentable) {
    original = naText
  } else if (isNegative) {
    original = '1' + absVal.toString(2).padStart(bits - 1, '0')
  } else {
    original = '0' + absVal.toString(2).padStart(bits - 1, '0')
  }

  // Inverse code (反码): for positive = original; for negative = sign bit + inverted magnitude bits
  let inverse = ''
  if (notRepresentable) {
    inverse = naText
  } else if (!isNegative) {
    inverse = original
  } else {
    // Sign bit stays 1, magnitude bits are inverted
    const magnitudeBits = absVal.toString(2).padStart(bits - 1, '0')
    const inverted = magnitudeBits.split('').map(b => b === '0' ? '1' : '0').join('')
    inverse = '1' + inverted
  }

  // Complement code (补码): for positive = original; for negative = inverse + 1
  let complement = ''
  if (!isNegative) {
    complement = original
  } else {
    // Calculate using BigInt for precision
    const complementBits = (bigPow2 - bigAbsVal).toString(2).padStart(bits, '0')
    complement = complementBits.slice(-bits) // Take only the last 'bits' characters
  }

  // Hex and octal from complement
  const hex = '0x' + (unsignedVal >>> 0).toString(16).toUpperCase()
  const oct = '0o' + (unsignedVal >>> 0).toString(8)

  return {
    original,
    inverse,
    complement,
    hex,
    oct,
    unsigned: String(unsignedVal),
  }
}

export function computeComplement64(value: number, bits: 64): ComplementResult | string {
  if (!Number.isInteger(value)) {
    return '请输入整数'
  }

  const isNegative = value < 0
  const absVal = BigInt(Math.abs(value))
  const bigTwo = BigInt(2)
  const bigPow2 = bigTwo ** BigInt(bits)

  // 与上面小位宽分支**同一条规则**：64 位的原码/反码同样只能表示
  // [-(2^63-1), 2^63-1]，传 -2^63 时会拼出 **65 位**串。
  const magnitudeMax = (2n ** BigInt(bits - 1)) - 1n
  const notRepresentable = isNegative && absVal > magnitudeMax
  const naText = `不可表示（${bits} 位原码/反码范围 [-${magnitudeMax.toString()}, ${magnitudeMax.toString()}]，仅补码支持 -${(magnitudeMax + 1n).toString()}）`

  // Original code
  let original = ''
  if (notRepresentable) {
    original = naText
  } else if (isNegative) {
    original = '1' + absVal.toString(2).padStart(bits - 1, '0')
  } else {
    original = '0' + absVal.toString(2).padStart(bits - 1, '0')
  }

  // Inverse code
  let inverse = ''
  if (notRepresentable) {
    inverse = naText
  } else if (!isNegative) {
    inverse = original
  } else {
    const magnitudeBits = absVal.toString(2).padStart(bits - 1, '0')
    const inverted = magnitudeBits.split('').map(b => b === '0' ? '1' : '0').join('')
    inverse = '1' + inverted
  }

  // Complement code
  let complement = ''
  if (!isNegative) {
    complement = original
  } else {
    complement = (bigPow2 - absVal).toString(2)
    while (complement.length < bits) {complement = '0' + complement}
    complement = complement.slice(-bits)
  }

  // Hex
  const unsignedVal = isNegative ? bigPow2 - absVal : absVal
  const hexStr = unsignedVal.toString(16).toUpperCase()
  const hex = '0x' + hexStr

  // Octal
  const octStr = unsignedVal.toString(8)
  const oct = '0o' + octStr

  return {
    original,
    inverse,
    complement,
    hex,
    oct,
    unsigned: unsignedVal.toString(),
  }
}

/* ─── 文本对比：把 diff 变更列表展开成带行号的展示行（纯函数，便于直接测试） ─── */

export interface DiffRow {
  type: 'added' | 'removed' | 'equal'
  marker: string
  value: string
  added?: boolean
  removed?: boolean
  lineNo: number
}

/**
 * `changes` 为 `diff` 库的返回（只用到 added / removed / value 三个字段）。
 *
 * 行号语义：removed 推进左行号、added 推进右行号、equal 同时推进；
 * 展示用行号 removed 取左、其余取右（与 `DiffTool.vue` 既有显示一致）。
 */
export function buildDiffRows(
  changes: Array<{ value: string; added?: boolean; removed?: boolean }>,
): DiffRow[] {
  const result: DiffRow[] = []
  let leftLineNo = 0
  let rightLineNo = 0

  for (const change of changes) {
    const type = change.added ? 'added' : change.removed ? 'removed' : 'equal'
    const marker = change.added ? '+' : change.removed ? '-' : ' '
    const value = change.value.replace(/\n$/, '')
    const lines = value.split('\n')
    for (const line of lines) {
      if (type === 'removed') {
        leftLineNo++
        result.push({ type, marker, value: line, added: change.added, removed: change.removed, lineNo: leftLineNo })
      } else if (type === 'added') {
        rightLineNo++
        result.push({ type, marker, value: line, added: change.added, removed: change.removed, lineNo: rightLineNo })
      } else {
        leftLineNo++
        rightLineNo++
        result.push({ type, marker, value: line, lineNo: rightLineNo })
      }
    }
  }
  return result
}

/* ─── OpenAPI 签名拼串（TreeMap 语义，纯函数，移出以便直接测试）─── */

/** TreeMap 语义：key 字典序；空字符串值不参与（Java 端约定"空字符不参与加/验签"） */
export function buildSignData(params: Record<string, unknown>): string {
  const keys = Object.keys(params)
    .filter(k => params[k] !== null && params[k] !== undefined && params[k] !== '')
    .sort()
  // ⚠️ 嵌套对象/数组必须拒绝，不能静默强转（2026-10-16 浏览器实测）。
  //   原实现 `${k}=${params[k]}` 会把对象强转成 "[object Object]" 参与签名：
  //
  //     输入 {"a":"z","b":{"x":1}}  →  待签名串 "a=z&b=[object Object]"
  //
  //   而 Java 端 TreeMap 里的对象 toString() 由具体 JSON 库决定
  //   （Hutool/fastjson 给 {"x":1}，Jackson 带空格，嵌套 key 顺序取决于
  //   服务端解析后的容器类型）—— 两边不一致时签名必然验不过，
  //   而用户这边看到的是"签名已生成"，排查方向会被完全带偏。
  //   所以宁可报错让用户先扁平化，也不产出一个静默错误的签名。
  //   （验签方向不同：服务端 data 本身是 TreeMap，序列化有序可复现，
  //   所以那里对 data 走 sortedJsonString 是成立的。）
  const nested = keys.filter(k => typeof params[k] === 'object')
  if (nested.length) {
    throw new Error(
      `参数含嵌套结构（${nested.join('、')}）。JS 与 Java 对对象的字符串化结果不同` +
      '（JS 得到 "[object Object]"，Java 取决于 JSON 库），无法保证签名一致，请先扁平化为字符串/数字/布尔。',
    )
  }
  return keys.map(k => `${k}=${params[k]}`).join('&')
}
