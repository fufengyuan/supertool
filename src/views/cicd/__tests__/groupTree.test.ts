import { describe, expect, it } from 'vitest'
import {
  UNGROUPED,
  buildGroupTree,
  collectGroupPaths,
  dedupeGroupPaths,
  flattenGroupTree,
  groupPathWithAncestors,
  isInGroupSubtree,
  normalizeGroupPath,
  replaceGroupPrefix,
} from '../groupTree'

/** 用字符串当配置，便于断言 */
function tree(entries: Array<[string, string[]]>) {
  return buildGroupTree(new Map(entries))
}

function rowKeys(rows: ReturnType<typeof flattenGroupTree<string>>): string[] {
  return rows.map(row => {
    if (row.kind === 'group') {return `g:${row.path}`}
    if (row.kind === 'empty') {return `e:${row.path}`}
    return `c:${row.config}`
  })
}

describe('CICD 分组树', () => {
  it('路径规范化：空白段 / 首尾斜杠 / 空路径', () => {
    expect(normalizeGroupPath(' 示例项目 / 测试环境 / 后端 ')).toBe('示例项目/测试环境/后端')
    expect(normalizeGroupPath('//A///B//')).toBe('A/B')
    expect(normalizeGroupPath('')).toBe(UNGROUPED)
    expect(normalizeGroupPath(null)).toBe(UNGROUPED)
    expect(normalizeGroupPath('   ')).toBe(UNGROUPED)
  })

  it('平铺分组自动成为一级节点，行为不变', () => {
    const roots = tree([
      ['生产环境', ['p1', 'p2']],
      ['测试环境', ['t1']],
    ])
    expect(roots.map(r => r.path)).toEqual(['生产环境', '测试环境'])
    expect(roots[0].depth).toBe(0)
    expect(roots[0].count).toBe(2)
    expect(roots[0].configs).toEqual(['p1', 'p2'])
  })

  it('斜杠路径派生出多级节点并累计子树数量', () => {
    const roots = tree([
      ['A', ['a1']],
      ['A/B', ['b1']],
      ['A/B/C', ['c1']],
      ['D', ['d1']],
    ])
    expect(roots.map(r => r.path)).toEqual(['A', 'D'])
    const a = roots[0]
    expect(a.count).toBe(3)
    expect(a.children.map(c => c.path)).toEqual(['A/B'])
    const b = a.children[0]
    expect(b.depth).toBe(1)
    expect(b.count).toBe(2)
    const c = b.children[0]
    expect(c.depth).toBe(2)
    expect(c.configs).toEqual(['c1'])
  })

  it('展开后先子分组后配置，并按深度增加缩进', () => {
    const roots = tree([
      ['A', ['a1']],
      ['A/B', ['b1']],
      ['A/B/C', ['c1']],
    ])
    const rows = flattenGroupTree(roots, new Set(collectGroupPaths(roots)), cfg => cfg)
    expect(rowKeys(rows)).toEqual(['g:A', 'g:A/B', 'g:A/B/C', 'c:c1', 'c:b1', 'c:a1'])
    const configs = rows.filter(r => r.kind === 'config')
    expect(configs.map(r => r.depth)).toEqual([3, 2, 1])
  })

  it('折叠父节点后隐藏整棵子树', () => {
    const roots = tree([
      ['A', ['a1']],
      ['A/B', ['b1']],
      ['D', ['d1']],
    ])
    const rows = flattenGroupTree(roots, new Set(['D']), cfg => cfg)
    expect(rowKeys(rows)).toEqual(['g:A', 'g:D', 'c:d1'])
  })

  it('空分组展开时给出一行 empty', () => {
    const roots = tree([['空组', []]])
    const rows = flattenGroupTree(roots, new Set(['空组']), cfg => cfg)
    expect(rowKeys(rows)).toEqual(['g:空组', 'e:空组'])
    expect(rows[1].depth).toBe(1)
  })

  it('前缀替换严格按段边界，不误伤 AB', () => {
    expect(replaceGroupPrefix('A/B/C', 'A/B', 'X')).toBe('X/C')
    expect(replaceGroupPrefix('A/B', 'A/B', 'X')).toBe('X')
    expect(replaceGroupPrefix('AB', 'A', 'X')).toBe('AB')
    expect(replaceGroupPrefix('未分组', 'A', 'X')).toBe(UNGROUPED)
    expect(isInGroupSubtree('A/B', 'A')).toBe(true)
    expect(isInGroupSubtree('AB', 'A')).toBe(false)
  })

  it('祖先链与去重', () => {
    expect(groupPathWithAncestors('A/B/C')).toEqual(['A', 'A/B', 'A/B/C'])
    expect(dedupeGroupPaths(['A/B', ' A / B ', 'A', 'A'])).toEqual(['A/B', 'A'])
  })

  it('同一路径的不同写法归并到同一节点', () => {
    const roots = tree([
      [' A / B ', ['x']],
      ['A/B', ['y']],
    ])
    expect(roots).toHaveLength(1)
    expect(roots[0].path).toBe('A')
    expect(roots[0].children[0].configs).toEqual(['x', 'y'])
  })
})