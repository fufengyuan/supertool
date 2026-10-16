<template>
  <div class="max-w-4xl mx-auto">
    <div class="mb-6">
      <h1 class="text-2xl font-bold">更多功能</h1>
      <p class="text-sm text-base-content/60 mt-1">低频使用的工具与开关，从菜单收进来集中跳转</p>
    </div>

    <div class="grid grid-cols-[repeat(auto-fill,minmax(220px,1fr))] gap-4">
      <button
        v-for="(item, i) in items"
        :key="item.path"
        class="mth-card bg-base-100 border border-base-content/10 rounded-xl p-5 text-left hover:border-primary/50 hover:shadow-md hover:-translate-y-0.5 transition-all duration-150 cursor-pointer"
        :style="{ animationDelay: `${Math.min(i * 45, 360)}ms` }"
        @click="router.push(item.path)"
      >
        <div class="flex items-center gap-2.5 mb-2">
          <span class="text-2xl">{{ item.icon }}</span>
          <span class="font-semibold text-base-content">{{ item.label }}</span>
        </div>
        <p class="text-xs text-base-content/55 m-0 leading-relaxed">{{ item.description }}</p>
      </button>
    </div>

    <!-- 开关区：从侧栏底部挪过来的低频开关 -->
    <div class="mt-8">
      <h2 class="text-sm font-bold text-base-content mb-3">开关</h2>
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-5 flex items-center justify-between">
        <div>
          <div class="flex items-center gap-2 font-semibold text-sm text-base-content mb-1">
            <SvgIcon name="checkCircle" size="16" />
            <span>悬浮待办</span>
          </div>
          <p class="text-xs text-base-content/55 m-0">打开或关闭桌面悬浮待办小球；关闭后在这里随时重新打开。</p>
        </div>
        <button class="btn btn-primary btn-sm" @click="toggleFloatingTodo">打开 / 关闭悬浮球</button>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'MoreToolsHub' })
import { useRouter } from 'vue-router'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { getTauriAPI, isTauri } from '@/utils/tauri-api'
import { useToast } from '@/composables/useToast'

const router = useRouter()
const toast = useToast()

const items = [
  {
    path: '/accounting',
    icon: '💰',
    label: '记账本',
    description: '日常收支记录与统计',
  },
  {
    path: '/alert',
    icon: '🔔',
    label: '告警',
    description: '服务器资源与服务异常监控事件，集中查看与跟进',
  },
  {
    path: '/weekly',
    icon: '📊',
    label: '周报',
    description: '汇总本周任务与工作量，生成周报',
  },
  {
    path: '/report',
    icon: '📜',
    label: '任务报告',
    description: '按时间维度查看任务完成情况与统计',
  },
  // ⚠️ 「看板」入口已移除（2026-10-14）。
  //
  // `KanbanBoard.vue` 的 UI 是完整的（六个状态列 + New Task 表单 + Dispatch），
  // 但它的 **16 个 `kanban_*` 命令在 core / tauri / webserver 三端都不存在** ——
  // 实测打开 /kanban 后点 Refresh 即报
  // 「Web 端暂未实现命令: kanban_list_boards / kanban_list_tasks」。
  //
  // 危害不是"少个功能"，而是**把一个完全不可用的功能摆成可用**：
  // 用户看到完整看板和新建表单，填完点 Create 才发现整条链路不存在，
  // 比压根没有入口更差（浪费用户时间 + 损害对其它功能的信任）。
  //
  // 为什么此前一直没被发现：`KanbanBoard.test.ts` 用
  // `vi.mock('@/utils/tauri-api')` 把整层后端打桩了，
  // 13 个用例全绿，而真实后端一次都没被调用过。
  //
  // 处置：**先摘掉入口**，组件与路由保留（实现完成后把这一项加回来即可）。
  // 若决定不做这个功能，再连同 `src/components/kanban/` 与路由一并删除。
  {
    path: '/projects',
    icon: '📁',
    label: '项目',
    description: '按项目维度组织任务与归档，含项目看板与详情',
  },
  {
    path: '/settings',
    icon: '⚙️',
    label: '设置',
    description: 'AI 模型配置、数据备份、磁盘清理与审计日志',
  },
]

/**
 * 打开/关闭待办悬浮球（关闭后同样的入口可重新打开）。
 *
 * ⚠️ 原实现是 `getTauriAPI().toggleFloatingTodo().catch(() => {})`
 * —— **catch 静默吞掉一切**。而 `toggle_floating_todo` 是桌面专属能力，
 * Web 版没有这个命令（2026-10-16 浏览器实测：点击后页面**毫无反应**，
 * 既不报错也不提示）。
 *
 * 静默失败是比报错更差的形式：用户不知道是"点到了"、
 * "在加载"、还是"这个功能没有"。这里按项目既有范式
 * （`isTauri()` + 明确提示）处理，并把真实错误暴露出来。
 */
async function toggleFloatingTodo() {
  if (!isTauri()) {
    toast.warning('悬浮待办小球需要桌面客户端（浏览器版未提供此能力）')
    return
  }
  try {
    await getTauriAPI().toggleFloatingTodo()
  } catch (err) {
    toast.error('切换悬浮球失败：' + ((err as Error)?.message || String(err)))
  }
}
</script>

<style scoped>
.mth-card { animation: mthIn .28s cubic-bezier(.32,.72,.35,1) both; }
@keyframes mthIn { from { opacity: 0; transform: translateY(8px); } to { opacity: 1; transform: none; } }
@media (prefers-reduced-motion: reduce) { .mth-card { animation: none; } }
</style>
