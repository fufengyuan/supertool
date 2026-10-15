import { describe, it, expect } from 'vitest'

/**
 * `updateTodoCompletionBasedOnSubtasks` 返回**对象**，不是布尔 ——
 * 误用会把父待办静默标记为完成。
 *
 * ## 回归背景（2026-10-16 浏览器实测，在旧 schema 库上走子任务流程）
 *
 * 在待办「子任务迁移实测」下添加子任务，随后发现：
 *
 *     子任务 probe-2          completed=0
 *     子任务 UI 实测子任务B    completed=0
 *     父待办                  completed=1   ← 两个子任务都没完成！
 *
 * 时间戳锁定因果：子任务建于 `20:05:18.259`，待办在 **38ms 后**
 * （`20:05:18.297`）被标记完成 —— 正是本次添加触发的链路。
 *
 * ## 根因

 * `tauri-api.ts` 的实现是：
 *
 *     updateTodoCompletionBasedOnSubtasks: async (todoId) =>
 *       tauriCall('update_todo_completion_based_on_subtasks', { todoId })
 *
 * `tauriCall` 返回**已解包的 `data`** —— 后端是
 * `Ok(json!({ "allCompleted": all_completed }))`，所以拿到的是
 * **对象** `{ allCompleted: false }`。
 *
 * 而 `SubtaskList.vue` 写的是：
 *
 *     const allCompleted = await api.updateTodoCompletionBasedOnSubtasks(id)
 *     emit('subtask-completed', { todoId, allCompleted })
 *
 * 对象**恒为 truthy** → `TodoList.handleSubtaskCompletion` 的
 * `if (data.allCompleted)` 成立 → `todoStore.toggleTodo(todo.id)`
 * → 父待办被切成已完成。
 *
 * ## 为什么严重
 *
 * 不只是显示问题：`completed` 会进**周报统计**、触发 `completedAt`
 * 与完成通知 —— 属**静默写坏数据**，且用户看到的是"任务莫名完成了"。
 */

const FILES = import.meta.glob('../SubtaskList.vue', {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const src = Object.values(FILES)[0]

/** 与修复后源码同源的取值逻辑 */
const interpret = (res: unknown): boolean =>
  typeof res === 'boolean' ? res : ((res as { allCompleted?: unknown } | null)?.allCompleted === true)

describe('子任务完成度回传的类型', () => {
  it('读到 SubtaskList.vue', () => {
    expect(src, '读不到 SubtaskList.vue').toBeTruthy()
  })

  /** ★ 核心：后端返回的对象不能被当布尔用 */
  it('对象 {allCompleted:false} 必须解析为 false', () => {
    expect(
      interpret({ allCompleted: false }),
      '对象恒为 truthy —— 直接当成 allCompleted 会让**每次增删子任务都把父待办标记完成**' +
        '（实测 38ms 内 completed 被置 1，且会污染周报统计）。',
    ).toBe(false)
    expect(interpret({ allCompleted: true })).toBe(true)
  })

  /** 反向：后端若哪天改成直接返回布尔，也要兼容 */
  it('布尔形状仍兼容', () => {
    expect(interpret(false)).toBe(false)
    expect(interpret(true)).toBe(true)
  })

  it('缺字段/null/undefined 一律按 false（宁可不动父任务）', () => {
    expect(interpret({})).toBe(false)
    expect(interpret(null)).toBe(false)
    expect(interpret(undefined)).toBe(false)
    expect(
      interpret({ allCompleted: 'false' }),
      '字符串 "false" 不得被当成真 —— 严格 === true',
    ).toBe(false)
  })

  /** 源码级：不得再把返回值直接当布尔 emit */
  it('源码里不再直接把返回值当 allCompleted', () => {
    const s = src!
    const code = s
      .split('\n')
      .filter((l) => !l.trim().startsWith('//'))
      .join('\n')
    expect(
      /const\s+allCompleted\s*=\s*await\s+api\.updateTodoCompletionBasedOnSubtasks/.test(code),
      '不得把 `tauriCall` 的返回值（对象 `{allCompleted}`）直接当布尔 —— ' +
        '对象恒 truthy，会把父待办静默标记为完成。',
    ).toBe(false)
    expect(
      /allCompleted\s*===\s*true/.test(code),
      '应按 `res.allCompleted === true` 严格取值',
    ).toBe(true)
  })
})
