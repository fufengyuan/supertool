import { describe, it, expect } from 'vitest'
import { isArchiveName, joinRemotePath, base64ToText, openActionForFile, EDITOR_MAX_BYTES } from '../sftpUtils'

/**
 * 双击行为的三个判据 —— 错了都不会报错，只会「静默不工作」：
 * 1) 压缩包判定错 → 双击走编辑器，用户以为卡住；
 * 2) 路径拼接错 → 根目录下拼出 //name，部分 SFTP 实现直接 No such file；
 * 3) 二进制判定错 → 把二进制塞进 textarea，保存后损坏原文件。
 */
describe('isArchiveName', () => {
  it('识别常见压缩包并忽略大小写', () => {
    expect(isArchiveName('app.zip')).toBe(true)
    expect(isArchiveName('APP.ZIP')).toBe(true)
    expect(isArchiveName('a.tar.gz')).toBe(true)
    expect(isArchiveName('a.tgz')).toBe(true)
    expect(isArchiveName('a.tar.bz2')).toBe(true)
    expect(isArchiveName('a.tar.xz')).toBe(true)
    expect(isArchiveName('a.tar')).toBe(true)
    // jar/war 本质是 zip，运维场景双击解压很常用
    expect(isArchiveName('server.jar')).toBe(true)
    expect(isArchiveName('ROOT.war')).toBe(true)
  })

  it('单文件压缩也要识别（日志轮转产物就是它）', () => {
    // 用户实测反馈：yudao-server.log.2026-11-01.0.gz 双击直接进编辑器，
    // 因为清单里只有 .tar.gz 没有 .gz —— 单文件压缩被漏掉了
    expect(isArchiveName('yudao-server.log.2026-11-01.0.gz')).toBe(true)
    expect(isArchiveName('a.GZ')).toBe(true)
    expect(isArchiveName('a.bz2')).toBe(true)
    expect(isArchiveName('a.xz')).toBe(true)
    expect(isArchiveName('a.zst')).toBe(true)
  })

  it('不把普通文件误判成压缩包', () => {
    expect(isArchiveName('app.log')).toBe(false)
    expect(isArchiveName('zip')).toBe(false)
    expect(isArchiveName('')).toBe(false)
  })
})

describe('openActionForFile', () => {
  it('目录 → 进入；压缩包 → 解压（含单文件 gz）', () => {
    expect(openActionForFile({ name: 'sub', type: 'directory' })).toBe('enter')
    expect(openActionForFile({ name: 'a.zip', type: 'file' })).toBe('extract')
    expect(openActionForFile({ name: 'base.log.0.gz', type: 'file' })).toBe('extract')
  })

  it('普通文件 → 编辑器', () => {
    expect(openActionForFile({ name: 'base.log', type: 'file', size: 1024 })).toBe('editor')
  })

  it('超大文件不进编辑器（避免几十 MB base64 进内存卡界面）', () => {
    expect(openActionForFile({ name: 'big.log', type: 'file', size: EDITOR_MAX_BYTES + 1 })).toBe('too-large')
    // 压缩包优先于体积：解压是服务端操作，与本地内存无关
    expect(openActionForFile({ name: 'big.zip', type: 'file', size: 999 * 1024 * 1024 })).toBe('extract')
  })
})

describe('joinRemotePath', () => {
  it('根目录不产生双斜杠', () => {
    expect(joinRemotePath('/', 'a.txt')).toBe('/a.txt')
    expect(joinRemotePath('', 'a.txt')).toBe('/a.txt')
  })

  it('普通目录正常拼接并去掉尾部斜杠', () => {
    expect(joinRemotePath('/var/log', 'a.log')).toBe('/var/log/a.log')
    expect(joinRemotePath('/var/log/', 'a.log')).toBe('/var/log/a.log')
  })
})

// 不用 Buffer：本项目 tsconfig 没有引入 node 类型（Buffer 会报 TS2591，
// 这正是此前阻塞打包的同一类问题），改用浏览器全局 btoa + TextEncoder。
const toBase64 = (bytes: Uint8Array): string => {
  let bin = ''
  for (const b of bytes) {bin += String.fromCharCode(b)}
  return btoa(bin)
}
const enc = (s: string) => toBase64(new TextEncoder().encode(s))

describe('base64ToText', () => {

  it('正常 UTF-8 文本可解码（含中文）', () => {
    expect(base64ToText(enc('hello 世界\n'))).toBe('hello 世界\n')
  })

  it('含 NUL 字节视为二进制', () => {
    expect(base64ToText(toBase64(Uint8Array.from([0x61, 0x00, 0x62])))).toBeNull()
  })

  it('非法 UTF-8 视为二进制', () => {
    // 0xFF 不是合法 UTF-8 起始字节
    expect(base64ToText(toBase64(Uint8Array.from([0xff, 0xfe, 0x41])))).toBeNull()
  })

  it('空内容与坏 base64 不抛异常', () => {
    expect(base64ToText('')).toBe('')
    expect(base64ToText('!!!not-base64!!!')).toBeNull()
  })
})
