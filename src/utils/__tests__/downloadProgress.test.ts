import { describe, it, expect } from 'vitest'
import { parseDownloadPercent } from '../downloadProgress'

describe('parseDownloadPercent', () => {
  it('解析文件级进度的百分比', () => {
    // 脚本侧实际输出形态：'人脸检测 45%（173/384 MB，1.2 MB/s，约 120 秒）'
    expect(parseDownloadPercent('人脸检测 45%（173/384 MB，1.2 MB/s，约 120 秒）')).toBe(45)
    expect(parseDownloadPercent('人脸检测 0%（0/384 MB）')).toBe(0)
    expect(parseDownloadPercent('人脸检测 100%（384/384 MB，用时 42 秒）')).toBe(100)
  })

  it('组级进度无百分比时返回 0（progress 退化为不确定态）', () => {
    expect(parseDownloadPercent('换脸模型共 3 个（合计约 575 MB），已就绪 0 个')).toBe(0)
    expect(parseDownloadPercent('第 2/3 个：人脸特征')).toBe(0)
  })

  it('越界值被夹到 0..100', () => {
    expect(parseDownloadPercent('999%')).toBe(100)
    expect(parseDownloadPercent('-5%')).toBe(0)
  })

  it('空/无百分比输入返回 0 而不是 NaN', () => {
    expect(parseDownloadPercent('')).toBe(0)
    expect(parseDownloadPercent(undefined as any)).toBe(0)
    expect(parseDownloadPercent('正在下载…')).toBe(0)
  })
})
