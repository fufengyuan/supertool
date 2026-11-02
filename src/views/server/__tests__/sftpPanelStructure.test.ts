import { describe, it, expect } from 'vitest'
import sfc from '../SftpPanel.vue?raw'

/**
 * 结构性回归：文件编辑器弹层必须挂在**根容器的直接子节点**上。
 *
 * ## 回归背景（2026-11-02，用户截图反馈「双击没展开内容」）
 *
 * 第一次实现时把弹层插进了文件列表的 <template v-if> 里 —— 补丁替换了文件里
 * 第一个 </template>，而它属于列表块。于是 absolute inset-0 相对的是列表容器：
 * 弹层只有一条的高度，内容挤成一行。功能上「打开了」，看起来却像没展开。
 *
 * 判据用不依赖 Vue 解析的硬信号（一次这类错就够，别再来第二次）：
 *  1) 弹层 <div> 起始缩进必须是 4 空格 = 根容器子节点层级（嵌套块是 6+）；
 *  2) 必须排在「删除确认对话框」之后 —— 那个弹层就是根的直接子节点、在列表块外；
 *  3) textarea 要有 min-h-0，否则 flex 子项在部分环境下撑不开。
 */
describe('SftpPanel 模板结构', () => {
  const editorIdx = sfc.indexOf('v-if="editorOpen"')

  it('弹层存在于模板中', () => {
    expect(editorIdx).toBeGreaterThan(-1)
  })

  it('弹层是根容器的直接子节点（4 空格缩进）', () => {
    expect(
      sfc.includes('\n    <div\n      v-if="editorOpen"'),
      '弹层 <div> 必须是根容器的直接子节点（4 空格缩进）；若被塞进列表的 v-if 模板里，' +
        'absolute inset-0 会相对列表容器，弹层只有一条高度',
    ).toBe(true)
  })

  it('弹层排在列表块与删除确认框之后', () => {
    const deleteDialogIdx = sfc.indexOf('删除确认对话框')
    expect(deleteDialogIdx).toBeGreaterThan(-1)
    expect(editorIdx).toBeGreaterThan(deleteDialogIdx)
  })

  it('编辑器文本域带 min-h-0（flex 布局下才撑得开）', () => {
    const tail = sfc.slice(editorIdx)
    expect(tail).toContain('min-h-0 flex-1 w-full resize-none')
  })
})
