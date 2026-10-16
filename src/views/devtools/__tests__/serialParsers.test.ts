import { describe, it, expect } from 'vitest'
import { simpleXmlParse, phpUnserialize } from '../toolUtils'

/**
 * 序列化转换器的两个纯解析器必须产出**正确结构**。
 *
 * ## 回归背景（2026-10-16 浏览器实测，本会话第 35、36 个缺陷）
 *
 * ### ① `simpleXmlParse` 每一层标签名重复
 *
 * 子节点走 `parseNode('<a>1</a>')`，而它的返回值**已含标签名**（`{a:"1"}`），
 * 父级又把它塞进 `children['a']` → 每层多包一次：
 *
 * ```text
 * <root><a>1</a></root>           → {"root":{"a":{"a":"1"}}}          应为 {"root":{"a":"1"}}
 * <root><c><d>true</d></c></root> → {"root":{"c":{"c":{"d":{"d":"true"}}}}}
 * ```
 *
 * 实测 `JSON → XML → JSON` 往返后
 * `{"list":[1,2],"name":"x"}` 变成
 * `{"root":{"list":[{"list":"1"},{"list":"2"}],"name":{"name":"x"}}}`
 * —— 而该工具的宣传语就是「双向互转」。
 *
 * ### ② `phpUnserialize` 从不产出数组
 *
 * 循环里用 `Object.assign(result, [])` 想把对象变成数组 ——
 * 对普通对象来说这是**空操作**，`Array.isArray` 恒为 false：
 *
 * ```text
 * a:1:{i:0;s:1:"x";} → {"0":"x"}   应为 ["x"]
 * ```
 *
 * 所以 `JSON → PHP Serialize → JSON` 里所有数组都变形为字符串键对象；
 * 而**同一工具的 Properties → JSON 能正确产出数组**（行为不一致）。
 *
 * 修法的判据与 PHP `json_encode` 一致：键恰为 `0..n-1` 连续整数 → 数组，
 * 否则 → 对象（稀疏整键 `i:3` / `i:7` 保持对象）。
 */

describe('simpleXmlParse：不得重复嵌套标签名', () => {
  /** ★ 核心：叶子标签只出现一次 */
  it('叶子值不被标签名二次包裹', () => {
    expect(simpleXmlParse('<root><a>1</a></root>')).toEqual({ root: { a: '1' } })
    expect(simpleXmlParse('<root><name>x</name></root>')).toEqual({ root: { name: 'x' } })
  })

  /** ★ 多层嵌套逐层不重复 */
  it('嵌套结构逐层正确', () => {
    expect(simpleXmlParse('<root><c><d>true</d></c></root>')).toEqual({
      root: { c: { d: 'true' } },
    })
  })

  /** 同名标签 → 数组（原逻辑，不得被我改坏） */
  it('重复标签收成数组', () => {
    expect(simpleXmlParse('<root><list>1</list><list>2</list></root>')).toEqual({
      root: { list: ['1', '2'] },
    })
  })

  /** 往返：这是缺陷的真实用户后果 */
  it('JSON→XML→JSON 形状保持（数组仍在、无重复键）', () => {
    const xml = '<root><list>1</list><list>2</list><name>x</name></root>'
    const parsed: any = simpleXmlParse(xml)
    expect(parsed.root.name, '叶子不应被包成 {name:"x"}').toBe('x')
    expect(Array.isArray(parsed.root.list), 'list 应为数组').toBe(true)
    expect(parsed.root.list).toEqual(['1', '2'])
  })

  /** 自闭合与声明/注释仍要处理 */
  it('边界形态', () => {
    expect(simpleXmlParse('<root><b/></root>')).toEqual({ root: { b: null } })
    expect(
      simpleXmlParse('<?xml version="1.0"?><root><a>1</a></root>'),
      '应剥掉 XML 声明',
    ).toEqual({ root: { a: '1' } })
    expect(
      simpleXmlParse('<root><!-- c --><a>1</a></root>'),
      '应剥掉注释',
    ).toEqual({ root: { a: '1' } })
  })
})

describe('phpUnserialize：PHP 列表必须还原成 JSON 数组', () => {
  /** ★ 核心：连续整键 → 数组 */
  it('列表（i:0..i:n）→ 数组', () => {
    expect(phpUnserialize('a:1:{i:0;s:1:"x";}')).toEqual(['x'])
    expect(phpUnserialize('a:2:{i:0;i:1;i:1;i:2;}')).toEqual([1, 2])
    expect(phpUnserialize('a:3:{i:0;s:1:"a";i:1;s:1:"b";i:2;s:1:"c";}')).toEqual(['a', 'b', 'c'])
  })

  /** 空数组 */
  it('空数组 → []', () => {
    expect(phpUnserialize('a:0:{}')).toEqual([])
  })

  /** 字符串键 → 对象（不得被误判成数组） */
  it('字典 → 对象', () => {
    expect(phpUnserialize('a:2:{s:1:"k";i:1;s:1:"v";i:2;}')).toEqual({ k: 1, v: 2 })
  })

  /** ★ 稀疏/乱序整键保持对象（与 PHP json_encode 一致） */
  it('非 0 起点的整键 → 对象', () => {
    expect(phpUnserialize('a:2:{i:3;s:1:"x";i:7;s:1:"y";}')).toEqual({ '3': 'x', '7': 'y' })
    // 起点是 0 但中间断号 → 对象
    expect(phpUnserialize('a:2:{i:0;s:1:"x";i:2;s:1:"y";}')).toEqual({ '0': 'x', '2': 'y' })
  })

  /** 嵌套：数组里套对象（往返 `{"a":1,"b":[1,2],"c":{"d":true}}`） */
  it('嵌套结构还原正确', () => {
    const ser = 'a:3:{s:1:"a";i:1;s:1:"b";a:2:{i:0;i:1;i:1;i:2;}s:1:"c";a:1:{s:1:"d";b:1;}}'
    expect(phpUnserialize(ser)).toEqual({ a: 1, b: [1, 2], c: { d: true } })
  })

  /** 标量类型：bool / null / float */
  it('标量与类型保真', () => {
    expect(phpUnserialize('b:1;')).toBe(true)
    expect(phpUnserialize('b:0;')).toBe(false)
    expect(phpUnserialize('N;')).toBe(null)
    expect(phpUnserialize('d:1.5;')).toBeCloseTo(1.5)
    expect(phpUnserialize('s:5:"hello";')).toBe('hello')
  })
})
