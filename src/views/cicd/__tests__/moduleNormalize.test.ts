import { describe, it, expect } from 'vitest'
import { normalizeModuleList, pathBase, stripLocalPrefix } from '../moduleNormalize'

const LOCAL = '/Users/otherdev/workspace/pre-pay/SRC/yudao'

describe('CICD 模块行规范化', () => {
  it('修正「所有模块都叫父模块名」，并用目录末段补名字', () => {
    const rows = normalizeModuleList([
      { moduleName: 'yudao', modulePath: 'SRC/yudao/yudao-server', checked: true },
      { moduleName: 'yudao', modulePath: 'SRC/yudao/yudao-module', checked: false },
    ], LOCAL)
    expect(rows.map(r => r.moduleName)).toEqual(['yudao-server', 'yudao-module'])
  })

  it('剥离 localPath 前缀，使 modulePath 相对代码目录', () => {
    const rows = normalizeModuleList([
      { moduleName: 'seller-api', modulePath: 'SRC/b2b2c/seller-api', checked: true },
    ], '/Users/otherdev/workspace/pre-pay/SRC/b2b2c')
    expect(rows[0].modulePath).toBe('seller-api')
  })

  it('绝对路径保持原样', () => {
    expect(stripLocalPrefix('/opt/app/seller-api', LOCAL)).toBe('/opt/app/seller-api')
  })

  it('按 modulePath + buildPath 去重，合并勾选态', () => {
    const rows = normalizeModuleList([
      { moduleName: 'a', modulePath: 'a', checked: false },
      { moduleName: 'a', modulePath: 'a', checked: true },
      { moduleName: 'b', modulePath: 'b', checked: true },
    ], LOCAL)
    expect(rows).toHaveLength(2)
    expect(rows[0].checked).toBe(true)
  })

  it('旧配置残留的父聚合根 buildPath（=localPath）清空，模块回到自身目录构建', () => {
    const rows = normalizeModuleList([
      { moduleName: 'yudao-server', modulePath: 'SRC/yudao/yudao-server', buildPath: 'SRC/yudao', checked: true },
    ], LOCAL)
    expect(rows[0].modulePath).toBe('yudao-server')
    expect(rows[0].buildPath).toBe('')
  })

  it('正常相对 buildPath 保留', () => {
    const rows = normalizeModuleList([
      { moduleName: 'seller-api', modulePath: 'seller-api', buildPath: 'SRC/b2b2c', checked: true },
    ], '/Users/otherdev/workspace/pre-pay')
    expect(rows[0].buildPath).toBe('SRC/b2b2c')
  })

  it('pathBase 兼容反斜杠与尾斜杠', () => {
    expect(pathBase('SRC\\yudao\\yudao-server/')).toBe('yudao-server')
  })
})
