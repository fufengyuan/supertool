import { describe, it, expect } from 'vitest'

/**
 * 数据存储单位：**标签前缀必须与 factor 的进制一致**。
 *
 * ## 回归背景（2026-10-16 浏览器实测，本会话第 41 个缺陷）
 *
 * `UnitTool.vue` 里 factor 全是 1024 进制，但标签写的是
 * KB / MB / GB / TB / PB —— 那是 **SI 十进制**前缀（10³、10⁶…）。
 *
 * 实测：选「兆字节 (MB)」输入 1 →
 *
 *     字节 (B) 1048576     ← 而 1 MB 在任何标准工具里是 1000000
 *     千字节 (KB) 1024     ← 那是 KiB
 *
 * 偏差 4.86%，且随量级放大（1 PB 差 12.6%）。
 * 用户拿它换算**磁盘容量 / 流量账单（都是 SI）**会得到系统性错误的数；
 * 换算**内存（二进制）**时数是对的，但标签在撒谎。
 *
 * 修正：改用 IEC 二进制前缀（KiB/MiB/GiB/…），标签与 factor 一致。
 * （后续已**另外**补上 SI 十进制单位 kB/MB/GB/TB/PB —— 见下面第二个 describe；
 *   磁盘容量 / 带宽按 SI 标注，缺了它用户换算硬盘时会系统性算错。）
 *
 * ## 判据形式
 *
 * 单位表是 `.vue` 里的局部 const，无法 import。这里用**源码提取**：
 * 把 `key/label/factor` 三元组解析出来，再断言**前缀与进制一致** ——
 * 这是数据层面的不变式，比"某几个字符串存在"强得多。
 * 同时带检测器有效性检查（必须解析出足够多条，否则解析失效）。
 */

const FILES = import.meta.glob('../tools/UnitTool.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

type Row = { key: string, label: string, factor: number }

/** 只允许纯数字算式（源文件里 factor 现在写成 `1000 / 3600` 这类表达式） */
function evalFactor(expr: string): number {
  const clean = expr.trim()
  // 允许：数字、算术运算符、括号，以及 Math.PI / Math.E 这类安全常量
  if (!/^(Math\.(PI|E)|[0-9eE+\-.* /()])+$/.test(clean)) return Number.NaN
  try {
    // 形态受上面白名单限制（只有数字与算术运算符），不会执行任意代码
    return Function(`"use strict";return (${clean})`)() as number
  } catch {
    return Number.NaN
  }
}

function parseUnits(): Row[] {
  const rows: Row[] = []
  const re = /\{\s*key:\s*'([^']+)',\s*label:\s*'([^']+)',\s*factor:\s*([^,\n]+?)\s*\}/g
  for (const m of String(src).matchAll(re)) {
    rows.push({ key: m[1], label: m[2], factor: evalFactor(m[3]) })
  }
  return rows
}

const SI_PREFIX = /^(kB|MB|GB|TB|PB|EB)$/i
const IEC_PREFIX = /^(KiB|MiB|GiB|TiB|PiB|EiB)$/

describe('UnitTool：单位标签前缀必须与 factor 进制一致', () => {
  const rows = parseUnits()

  /** ★ 检测器有效性：必须解析出足量条目，否则所有断言都会空洞通过 */
  it('源码解析有效（防止永远绿）', () => {
    expect(src, '读不到 UnitTool.vue').toBeTruthy()
    expect(rows.length, '解析出的单位条目太少 —— 正则与源码格式脱节').toBeGreaterThan(40)
    // 已知应当存在的项，证明解析真的跑到了数据
    expect(rows.some((r) => r.key === 'B')).toBe(true)
    expect(rows.some((r) => r.key === 'm')).toBe(true)
    expect(rows.some((r) => r.key === 'kg')).toBe(true)
    // ★ factor 全部必须是可计算的数（有表达式没被求值时会得到 NaN）
    const nan = rows.filter((r) => !Number.isFinite(r.factor))
    expect(nan.map((r) => `${r.key}=${r.factor}`), '有条目的 factor 解析成 NaN —— 求值逻辑失效').toEqual([])
  })

  /** ★ 核心不变式：SI 前缀名不得配 1024 进制的 factor */
  it('SI 十进制前缀（KB/MB/GB…）不得用 1024 进制的 factor', () => {
    const bad = rows.filter((r) => {
      // 只看存储类（这些 key 历史上被写成 KB/MB/GB…）
      if (!/^(K|M|G|T|P|E)i?B$/.test(r.key)) return false
      const isSIName = SI_PREFIX.test(r.key)
      const isBinaryFactor = r.factor !== 0 && Math.log2(r.factor) % 10 === 0 && r.factor > 1 && !Number.isInteger(r.factor / 1000)
      return isSIName && isBinaryFactor
    })
    expect(
      bad.map((b) => `${b.key}=${b.factor}`),
      '标签用 SI 十进制名（KB/MB/GB…）但 factor 是 1024 进制 —— ' +
        '用户按 SI 理解会系统性算错（实测 1 "MB" 给 1048576 字节，应为 1000000）。',
    ).toEqual([])
  })

  /** ★ 反向：1024 进制的项必须叫 KiB/MiB/… */
  it('1024 进制的存储单位必须使用 IEC 前缀', () => {
    const binary = rows.filter((r) => r.factor === 1024 || r.factor === 1048576
      || r.factor === 1073741824 || r.factor === 1099511627776 || r.factor === 1125899906842624)
    expect(binary.length, '解析不到 1024 进制项说明解析失效').toBeGreaterThan(0)
    for (const b of binary) {
      expect(IEC_PREFIX.test(b.key), `${b.key}（factor=${b.factor}）应改用 IEC 前缀名`).toBe(true)
      expect(
        b.label.includes(b.key),
        `${b.key} 的 label 必须包含该前缀，避免名实不符：${b.label}`,
      ).toBe(true)
    }
  })

  /** 数值本身不得因改名而变动（防"改标签顺手改数学"） */
  it('factor 序列仍是 1024 的幂', () => {
    const seq = [1024, 1048576, 1073741824, 1099511627776, 1125899906842624]
    for (const f of seq) {
      expect(rows.some((r) => r.factor === f), `缺少 factor=${f}`).toBe(true)
    }
  })

  /** 其他类别不受影响：SI 前缀配 10 进制 factor 是对的 */
  it('长度类（km 等）保持 SI 语义', () => {
    const km = rows.find((r) => r.key === 'km')
    expect(km, '解析不到千米').toBeTruthy()
    expect(km!.factor).toBe(1000)
  })
})

describe('UnitTool：数据存储的 SI 十进制单位（kB/MB/GB/TB/PB）', () => {
  /**
   * 2026-10 新增：上一轮把 1024 进制的项改名为 IEC（KiB/MiB/…）之后，
   * SI 十进制单位是**缺失**的 —— 而磁盘容量、网络带宽、流量账单
   * 全都按 SI 标注（1 MB = 10⁶ B）。缺了它，用户换算硬盘容量时
   * 只能拿到偏 4.86 %～12.6 % 的数（GB vs GiB）。
   *
   * 这里锁三件事：
   *   1. 五档 SI 单位存在，且因子是**精确的 10 的幂**（不是近似、不是 1024）；
   *   2. SI 与同名 IEC 档**必须不相等**（GB ≠ GiB），否则等于白加；
   *   3. 相邻档之间保持 1000 倍递推，同 IEC 侧保持 1024 倍递推。
   */
  const rows = parseUnits()
  const f = (k: string) => {
    const r = rows.find((x) => x.key === k)
    expect(r, `解析不到 ${k}（解析器失效？）`).toBeTruthy()
    return r!.factor
  }

  const SI: Record<string, number> = { kB: 1e3, MB: 1e6, GB: 1e9, TB: 1e12, PB: 1e15 }
  const IEC: Record<string, number> = {
    KiB: 1024, MiB: 1048576, GiB: 1073741824, TiB: 1099511627776, PiB: 1125899906842624,
  }

  /** ★ 检测器有效性：断言必须建立「真的解析到了这几行」之上，否则空洞通过 */
  it('五档 SI 单位都能被解析到，且 label 含各自前缀', () => {
    for (const key of Object.keys(SI)) {
      const r = rows.find((x) => x.key === key)
      expect(r, `解析不到 ${key} —— 解析正则与源码格式脱节`).toBeTruthy()
      expect(r!.label.includes(key), `${key} 的 label 必须含该前缀，避免名实不符：${r!.label}`).toBe(true)
    }
  })

  it('SI 因子是精确的 10 的幂（不得写成近似或 1024 进制）', () => {
    const bad: string[] = []
    for (const [key, exact] of Object.entries(SI)) {
      const got = f(key)
      if (got !== exact) bad.push(`${key}: 写 ${got} 应为 ${exact}`)
      // 独立复核：10^3n 且不是 2 的幂（2 的幂意味着误用了 1024 进制）
      const n = Math.log10(got)
      if (!Number.isInteger(n) || n % 3 !== 0) bad.push(`${key}: ${got} 不是 10 的 3 次幂整数倍`)
      if (Number.isInteger(Math.log2(got))) bad.push(`${key}: ${got} 是 2 的幂，疑似 1024 进制`)
    }
    expect(bad, 'SI 十进制存储单位因子有误：' + bad.join(' | ')).toEqual([])
  })

  /** ★ 同名片段不能同值：加了 SI 却与 IEC 相等，等于没加 */
  it('SI 与 IEC 同名档位不相等（GB ≠ GiB）', () => {
    const pairs: Array<[string, string]> = [['kB', 'KiB'], ['MB', 'MiB'], ['GB', 'GiB'], ['TB', 'TiB'], ['PB', 'PiB']]
    for (const [a, b] of pairs) {
      expect(f(a), `${a} 与 ${b} 按定义不同（10^3 vs 2^10），同值即有一侧写错`).not.toBe(f(b))
    }
    // 递推关系：SI 相邻档 1000 倍，IEC 相邻档 1024 倍
    expect(Math.abs(f('PB') / f('TB') - 1000), 'SI 相邻档应为 1000 倍').toBeLessThan(1e-9)
    expect(Math.abs(f('PiB') / f('TiB') - 1024), 'IEC 相邻档应为 1024 倍').toBeLessThan(1e-9)
  })

  /** 换算链路：1 GB → MB / B 的期望值（源码因子驱动，非硬编码结果） */
  it('SI 侧换算自洽：1 GB = 1000 MB = 10^9 B', () => {
    const toB = (v: number, k: string) => v * f(k)
    const fromB = (v: number, k: string) => v / f(k)
    const oneGbInBytes = toB(1, 'GB')
    expect(oneGbInBytes).toBe(1e9)
    // 使用 toBeCloseTo 处理浮点精度
    expect(fromB(oneGbInBytes, 'MB')).toBeCloseTo(1000, 9)
    // 往返：1 MB → 字节 → MB 必须回到 1
    expect(fromB(toB(1, 'MB'), 'MB')).toBeCloseTo(1, 9)
    expect(toB(1, 'MB')).toBe(1e6)
  })

  /** IEC 侧不受新增加入影响（防"顺手改数学"） */
  it('IEC 五档因子保持 1024 的幂', () => {
    for (const [key, exact] of Object.entries(IEC)) {
      expect(f(key), `${key} 因子被改动`).toBe(exact)
    }
  })
})

describe('UnitTool：有精确定义的因子必须用精确值', () => {
  /**
   * ★ 回归（2026-10-16 浏览器实测，本会话第 42 个缺陷）：
   *   原先 13 个因子写成 4~5 位舍入小数，于是
   *
   *       1 m/s → 3.599712023 km/h   （定义上应精确等于 3.6）
   *
   *   单位换算器的全部价值就是准确；偏差虽只 ~0.008%，
   *   但用户无法判断是工具错还是自己错。
   */
  const rows = parseUnits()

  /** ★ 先证明解析器能读到带表达式的新格式（否则下面全部空洞通过） */
  it('解析器能读到表达式形式的 factor', () => {
    expect(rows.length, '解析出的条目太少 —— 正则与源码格式脱节').toBeGreaterThan(40)
    const kmh = rows.find((r) => r.key === 'kmh')
    expect(kmh, '解析不到 kmh').toBeTruthy()
    // 源码里现在写的是 `1000 / 3600`，若解析器不吃表达式会得到 NaN
    expect(Number.isFinite(kmh!.factor), `factor 应为数值，实际 ${kmh!.factor}`).toBe(true)
  })

  /** ★ 精确因子逐个核对（期望值独立算出） */
  it('精确定义的因子不再有舍入误差', () => {
    const want: Record<string, number> = {
      kmh: 1000 / 3600,
      mph: 1609.344 / 3600,
      kn: 1852 / 3600,
      ft2: 0.3048 * 0.3048,
      in2: 0.0254 * 0.0254,
      gal: 3.785411784,
      qt: 3.785411784 / 4,
      pt: 3.785411784 / 8,
      floz: 3.785411784 / 128,
      cup: 3.785411784 / 16,
      oz: 0.45359237 / 16,
      lb: 0.45359237,
      st: 0.45359237 * 14,
    }
    const bad: string[] = []
    for (const [key, exact] of Object.entries(want)) {
      const r = rows.find((x) => x.key === key)
      if (!r) { bad.push(`${key}: 解析不到`); continue }
      // 相对误差容忍到浮点表示本身（1e-12），不接受任何人为舍入
      if (Math.abs(r.factor - exact) / exact > 1e-12) {
        bad.push(`${r.key}: 写 ${r.factor} 应为 ${exact}`)
      }
    }
    expect(bad, '以下因子被写成舍入值：' + ' ' + bad.join(' | ')).toEqual([])
  })

  /** 反向不变式：派生关系必须成立（qt = gal/4 等） */
  it('英制容量/重量保持内部派生一致', () => {
    const g = (k: string) => rows.find((r) => r.key === k)!.factor
    // toBeCloseTo 只接受 (num, precisionDigits)，消息要作为 expect 的第二参数
    expect(Math.abs(g('qt') * 4 - g('gal')) / g('gal'), '夸脱×4 应等于加仑').toBeLessThan(1e-12)
    expect(Math.abs(g('floz') * 128 - g('gal')) / g('gal'), '液盎司×128 应等于加仑').toBeLessThan(1e-12)
    expect(Math.abs(g('oz') * 16 - g('lb')) / g('lb'), '盎司×16 应等于磅').toBeLessThan(1e-12)
    expect(Math.abs(g('st') / 14 - g('lb')) / g('lb'), '英石/14 应等于磅').toBeLessThan(1e-12)
  })
})

describe('UnitTool：其余类别的精确因子（第二批，本会话第 43 个缺陷）', () => {
  /**
   * ★ 我第一轮的扫描只覆盖了 14 个键，**漏掉 16 个同型问题**：
   *   `psi / mmHg / Torr / hp / BTUh / BTU / eV / lbft3 / lbin3 / lbf /
   *    pdl / acre / tbsp / tsp / ly / au`
   *   —— 都是「定义精确却写成四舍五入」。
   *   教训：**扫描字典覆盖不全 == 结论为假**。第一批里我看到 psi/lbf
   *   偏差 ~0.00003% 就放过了，那是同一形态，不该放过。
   *
   * 顺带发现一个更实的错：**mmHg 与 Torr 被写成同一个 133.322**，
   * 而按定义两者并不相等：
   *
   *     mmHg(conventional) = 133.322387415 Pa
   *     Torr              = 101325/760  = 133.322368421… Pa
   */
  const rows = parseUnits()
  const f = (k: string) => {
    const r = rows.find((x) => x.key === k)
    expect(r, `解析不到 ${k}（解析器失效？）`).toBeTruthy()
    return r!.factor
  }

  it('第二批因子等于权威精确定义', () => {
    const want: Array<[string, number]> = [
      ['psi', 0.45359237 * 9.80665 / (0.0254 * 0.0254)],
      ['mmHg', 133.322387415],
      ['Torr', 101325 / 760],
      ['hp', 550 * 0.3048 * 0.45359237 * 9.80665],
      ['BTUh', 1055.05585262 / 3600],
      ['BTU', 1055.05585262],
      ['eV', 1.602176634e-19],
      ['lbft3', 0.45359237 / (0.3048 ** 3)],
      ['lbin3', 0.45359237 / (0.0254 ** 3)],
      ['lbf', 0.45359237 * 9.80665],
      ['pdl', 0.45359237 * 0.3048],
      ['acre', 43560 * 0.3048 * 0.3048],
      ['tbsp', 3.785411784 / 256],
      ['tsp', 3.785411784 / 768],
      ['ly', 9460730472580800],
      ['au', 149597870700],
    ]
    const bad: string[] = []
    for (const [k, exact] of want) {
      if (Math.abs(f(k) - exact) / exact > 1e-12) bad.push(`${k}: 写 ${f(k)} 应为 ${exact}`)
    }
    expect(bad, '仍有舍入值：' + bad.join(' | ')).toEqual([])
  })

  /** ★ mmHg 与 Torr 是两个不同的单位，不得同值 */
  it('mmHg 与 Torr 不相等（曾被写成同一个数）', () => {
    expect(f('mmHg'), '两者按定义不同').not.toBe(f('Torr'))
    expect(Math.abs(f('mmHg') - f('Torr')) / f('Torr'), '差异极小但存在').toBeGreaterThan(1e-8)
  })

  /** 派生关系：psi = lbf / in²；acre = 43560 ft² */
  it('跨类别派生关系成立', () => {
    expect(f('psi') * 0.0254 * 0.0254).toBeCloseTo(f('lbf'), 9)
    expect(f('acre') / (0.3048 * 0.3048)).toBeCloseTo(43560, 6)
    expect(f('tbsp') * 3).toBeCloseTo(f('tsp') * 3 * 3, 12)
    expect(f('BTUh') * 3600).toBeCloseTo(f('BTU'), 9)
  })
})
