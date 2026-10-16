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
 * （是否**另外**提供 SI 十进制单位属产品取舍，见 `docs/pending-decisions.md`。）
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

function parseUnits(): Row[] {
  const rows: Row[] = []
  const re = /\{\s*key:\s*'([^']+)',\s*label:\s*'([^']+)',\s*factor:\s*([0-9.]+)\s*\}/g
  for (const m of String(src).matchAll(re)) {
    rows.push({ key: m[1], label: m[2], factor: Number(m[3]) })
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
