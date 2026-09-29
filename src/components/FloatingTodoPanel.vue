<template>
  <div class="floating-todo-panel" :data-theme="theme" :class="{ 'ball-mode': collapsed }">
    <!-- 小球模式：收起后只占一个球的大小；默认形态 -->
    <div
      v-if="collapsed"
      class="ball"
      @mousedown="onBallMouseDown"
      @contextmenu.prevent="closeWindow"
      title="点击展开，拖拽移动（右键关闭）"
    >
      <SvgIcon name="check" size="26" :stroke-width="3" class="ball-icon" />
      <span v-if="pendingCount > 0" class="ball-badge">{{ pendingCount > 99 ? '99+' : pendingCount }}</span>
    </div>

    <!-- 展开模式 -->
    <template v-else>
      <div class="expanded-wrapper bg-base-100">

      <!-- ═══ 详情视图：点击任务后展示完整内容（列表文本被 truncate 看不全）═══ -->
      <template v-if="detailTodo">
        <div
          class="title-bar flex items-center justify-between px-3 py-2 bg-base-200 border-b border-base-content/10 select-none rounded-t-lg"
          style="cursor: grab !important;"
          @mousedown="onTitleMouseDown"
        >
          <button
            @click.stop="detailTodo = null"
            class="btn btn-xs btn-ghost px-1 -ml-1 text-base-content/70 hover:text-base-content"
            title="返回列表"
          ><SvgIcon name="arrowLeft" size="13" /> 返回</button>
          <span class="text-xs font-semibold text-base-content tracking-wider">待办详情</span>
          <button
            @click.stop="detailTodo = null"
            class="btn btn-xs btn-ghost px-1 text-base-content/50 hover:text-error"
            title="关闭详情"
          ><SvgIcon name="x" size="13" /></button>
        </div>

        <div class="content-area p-3 overflow-y-auto" style="max-height: 456px;">
          <!-- 标题：完整文本，不截断 -->
          <h3
            class="text-sm font-semibold leading-relaxed break-words whitespace-pre-wrap"
            :class="{ 'line-through text-base-content/40': detailTodo.completed }"
          >{{ detailTodo.text || '（无内容）' }}</h3>

          <!-- 完整描述（主窗口里填写的内容，悬浮窗纯文本展示） -->
          <div
            v-if="detailDescription"
            class="mt-2.5 text-xs leading-relaxed text-base-content/70 whitespace-pre-wrap break-words pl-2.5 border-l-2 border-base-content/15"
          >{{ detailDescription }}</div>

          <!-- 元信息 -->
          <div class="mt-3.5 space-y-1.5 text-xs">
            <div class="flex gap-2">
              <span class="text-base-content/45 w-14 flex-shrink-0">项目</span>
              <span class="flex items-center gap-1.5 min-w-0">
                <span
                  v-if="detailProjectColor" class="inline-block w-2 h-2 rounded-full flex-shrink-0"
                  :style="{ backgroundColor: detailProjectColor }"
                ></span>
                <span class="truncate">{{ detailProjectName }}</span>
              </span>
            </div>
            <div class="flex gap-2">
              <span class="text-base-content/45 w-14 flex-shrink-0">优先级</span>
              <span :class="detailPriorityClass">{{ detailPriorityLabel }}</span>
            </div>
            <div v-if="detailTodo.dueDate" class="flex gap-2">
              <span class="text-base-content/45 w-14 flex-shrink-0">截止</span>
              <span>{{ detailTodo.dueDate }}</span>
            </div>
            <div v-if="detailTodo.tag" class="flex gap-2">
              <span class="text-base-content/45 w-14 flex-shrink-0">标签</span>
              <span class="badge badge-ghost badge-xs">{{ detailTodo.tag }}</span>
            </div>
            <div v-if="detailTodo.createdAt" class="flex gap-2">
              <span class="text-base-content/45 w-14 flex-shrink-0">创建</span>
              <span class="text-base-content/60">{{ fmtTime(detailTodo.createdAt) }}</span>
            </div>
            <div v-if="detailTodo.completedAt" class="flex gap-2">
              <span class="text-base-content/45 w-14 flex-shrink-0">完成于</span>
              <span class="text-base-content/60">{{ fmtTime(detailTodo.completedAt) }}</span>
            </div>
          </div>

          <!-- 操作 -->
          <button
            @click="toggleDone(detailTodo)"
            class="btn w-full mt-4"
            :class="detailTodo.completed ? 'btn-ghost btn-xs text-base-content/60' : 'btn-primary btn-xs'"
          >
            <SvgIcon name="check" size="12" />
            {{ detailTodo.completed ? '标记为未完成' : '标记为已完成' }}
          </button>
          <button
            @click="deleteTodo(detailTodo)"
            class="btn btn-ghost btn-xs w-full mt-1.5 text-base-content/50 hover:text-error"
          >
            <SvgIcon name="x" size="12" /> 删除
          </button>
        </div>
      </template>

      <!-- ═══ 列表视图（原有）═══ -->
      <template v-else>
      <div
        class="title-bar flex items-center justify-between px-3 py-2 bg-base-200 border-b border-base-content/10 select-none rounded-t-lg"
        style="cursor: grab !important;"
        @mousedown="onTitleMouseDown"
      >
        <span class="text-xs font-semibold text-base-content tracking-wider flex items-center gap-1.5">
          <SvgIcon name="checkCircle" size="14" class="text-primary" />
          <span>待办</span>
          <span class="text-[10px] text-base-content/40">({{ pendingCount }})</span>
        </span>
        <button
          @click.stop="togglePin"
          class="btn btn-xs btn-ghost px-1"
          :class="{ 'text-primary': pinned }"
          :title="pinned ? '取消置顶' : '置顶'"
        ><SvgIcon name="mapPin" size="13" /></button>
        <button
          @click.stop="closeWindow"
          class="btn btn-xs btn-ghost px-1 text-base-content/50 hover:text-error"
          title="关闭悬浮待办（可从主窗口侧边栏重新打开）"
        ><SvgIcon name="x" size="13" /></button>
      </div>

      <div class="content-area p-3 space-y-3">
        <!-- Quick add -->
        <div class="flex gap-1.5">
          <select
            v-model="selectedProjectId"
            class="select select-bordered select-xs w-24 bg-base-200 text-xs cursor-pointer"
          >
            <option value="">无项目</option>
            <option v-for="p in projects" :key="p.id" :value="p.id">{{ p.name }}</option>
          </select>
          <input
            v-model="newTodoText"
            @keydown.enter="addTodo"
            placeholder="快速添加待办，回车确认"
            class="input input-bordered input-xs flex-1 bg-base-200 text-xs"
          />
          <button @click="addTodo" class="btn btn-xs btn-primary" :disabled="!newTodoText.trim()">
            添加
          </button>
        </div>

        <!-- Todo list -->
        <div class="todo-list max-h-[350px] overflow-y-auto">
          <template v-for="group in groupedTodos" :key="group.projectId ?? '__none__'">
            <!-- 分组头部 -->
            <div class="flex items-center gap-2 px-1 py-1.5 mt-1.5 mb-0.5 border-b border-base-content/10 first:mt-0">
              <span
                v-if="group.project"
                class="flex items-center gap-1.5 text-[11px] font-semibold text-base-content/70 pl-2 border-l-[3px]"
                :style="group.project.color ? { borderLeftColor: group.project.color } : {}"
              >
                <span v-if="group.project.color" class="inline-block w-2 h-2 rounded-full" :style="{ backgroundColor: group.project.color }"></span>
                {{ group.project.name }}
                <span class="badge badge-ghost badge-xs ml-0.5">{{ group.todos.length }}</span>
              </span>
              <span v-else class="flex items-center gap-1.5 text-[11px] font-semibold text-base-content/50 pl-2 border-l-[3px] border-transparent">
                <span class="inline-block w-2 h-2 rounded-full bg-base-content/30"></span>
                无项目
                <span class="badge badge-ghost badge-xs ml-0.5">{{ group.todos.length }}</span>
              </span>
            </div>
            <!-- 分组内的任务 -->
            <div
              v-for="todo in group.todos"
              :key="todo.id"
              class="todo-item flex items-center gap-2 px-2 py-1.5 rounded-lg hover:bg-base-200/50 transition-colors group"
            >
              <button
                @click="toggleDone(todo)"
                class="w-4 h-4 rounded border border-base-content/30 flex items-center justify-center flex-shrink-0 hover:border-primary transition-colors"
                :class="{ 'bg-primary border-primary': todo.completed }"
              >
                <SvgIcon v-if="todo.completed" name="check" size="10" class="text-white" />
              </button>
              <span
                class="flex-1 text-xs text-base-content truncate cursor-pointer hover:text-primary transition-colors"
                :class="{ 'line-through text-base-content/40': todo.completed }"
                title="点击查看详情"
                @click.stop="detailTodo = todo"
              >{{ todo.text }}</span>
              <button
                @click="deleteTodo(todo)"
                class="opacity-0 group-hover:opacity-100 text-base-content/30 hover:text-error transition-all px-1"
              ><SvgIcon name="x" size="11" /></button>
            </div>
          </template>
          <div v-if="groupedTodos.length === 0" class="text-[11px] text-base-content/40 text-center py-6">
            ✨ 暂无待办任务
          </div>
        </div>
      </div>
      </template>
      </div>
    </template>
  </div>
</template>
<script setup lang="ts">
import { ref, computed, watch, onMounted, onUnmounted } from 'vue'
import { getTauriAPI } from '../utils/tauri-api'
import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window'
import SvgIcon from './ui/SvgIcon.vue'

interface Project {
  id: string
  name: string
  color?: string
}

interface Todo {
  id: string
  text: string
  completed: boolean
  priority?: string
  projectId?: string
  // 详情视图用（后端 todos 表字段，旧数据可能没有）
  description?: string
  dueDate?: string | null
  tag?: string | null
  createdAt?: string | null
  updatedAt?: string | null
  completedAt?: string | null
}

interface TodoGroup {
  projectId: string | null
  project: Project | null
  todos: Todo[]
}

const EXPANDED_WIDTH = 340
const EXPANDED_HEIGHT = 500
const BALL_SIZE = 56
// 点击 vs 拖拽判定：mouseup 时若移动距离 < 此值且耗时 < 300ms，视为点击
const CLICK_THRESHOLD_PX = 5
const CLICK_THRESHOLD_MS = 300

const theme = ref('dark')
// 默认显示悬浮球；点击球展开，标题栏点击折叠回球
const collapsed = ref(true)
const pinned = ref(false)
const newTodoText = ref('')
const selectedProjectId = ref('')
const projects = ref<Project[]>([])
const todos = ref<Todo[]>([])

const pendingTodos = computed(() => todos.value.filter(t => !t.completed))
const pendingCount = computed(() => pendingTodos.value.length)

/** 详情视图：当前查看的任务（null = 列表视图） */
const detailTodo = ref<Todo | null>(null)

const detailDescription = computed(() => (detailTodo.value?.description || '').trim())
const detailProjectName = computed(() => {
  const pid = detailTodo.value?.projectId
  if (!pid) {return '无项目'}
  return projects.value.find(p => p.id === pid)?.name || '未知项目'
})
const detailProjectColor = computed(() => {
  const pid = detailTodo.value?.projectId
  return pid ? projects.value.find(p => p.id === pid)?.color : undefined
})
const detailPriorityLabel = computed(() => {
  switch (detailTodo.value?.priority) {
    case 'high': {return '高'}
    case 'low': {return '低'}
    default: {return '中'}
  }
})
const detailPriorityClass = computed(() => {
  switch (detailTodo.value?.priority) {
    case 'high': {return 'text-error'}
    case 'low': {return 'text-success'}
    default: {return 'text-base-content/80'}
  }
})

/** "2026-09-28T14:30:00" → "2026-09-28 14:30"（无效值原样返回） */
function fmtTime(v: string | null | undefined): string {
  if (!v) {return ''}
  const m = v.match(/^(\d{4}-\d{2}-\d{2})[T ](\d{2}:\d{2})/)
  return m ? `${m[1]} ${m[2]}` : v
}


const groupedTodos = computed<TodoGroup[]>(() => {
  const active = pendingTodos.value
  if (active.length === 0) {return []}

  // Build project map
  const projectMap = new Map<string, Project>()
  for (const p of projects.value) {
    projectMap.set(p.id, p)
  }

  // Group by projectId
  const groupMap = new Map<string | null, Todo[]>()
  for (const todo of active) {
    const pid = todo.projectId || null
    if (!groupMap.has(pid)) {groupMap.set(pid, [])}
    groupMap.get(pid)!.push(todo)
  }

  // Build group array
  const groups: TodoGroup[] = []
  for (const [pid, todos] of groupMap) {
    groups.push({
      projectId: pid,
      project: pid ? projectMap.get(pid) || null : null,
      todos,
    })
  }

  // Sort: projects first (by order), no-project last
  const projectOrder = new Map<string, number>()
  projects.value.forEach((p, i) => projectOrder.set(p.id, i))
  groups.sort((a, b) => {
    if (a.projectId === null) {return 1}
    if (b.projectId === null) {return -1}
    return (projectOrder.get(a.projectId) ?? Infinity) - (projectOrder.get(b.projectId) ?? Infinity)
  })

  return groups
})

async function loadTodos() {
  try {
    const raw = await getTauriAPI().getTodos()
    todos.value = (Array.isArray(raw) ? raw : (raw?.todos || raw?.data || [])).filter((t: any) => t && t.id)
  } catch {
    // ignore
  }
}

async function addTodo() {
  const text = newTodoText.value.trim()
  if (!text) {return}
  newTodoText.value = ''
  try {
    const todoData: any = { text, priority: 'medium' }
    if (selectedProjectId.value) {
      todoData.projectId = selectedProjectId.value
    }
    await getTauriAPI().addTodo(todoData)
    await loadTodos()
  } catch {
    // ignore
  }
}

async function toggleDone(todo: Todo) {
  try {
    await getTauriAPI().updateTodo?.({ id: todo.id, completed: !todo.completed } as any)
    todo.completed = !todo.completed
  } catch {
    // ignore
  }
}

async function deleteTodo(todo: Todo) {
  try {
    await getTauriAPI().deleteTodo?.(todo.id as any)
    todos.value = todos.value.filter(t => t.id !== todo.id)
    // 正在详情里删掉的：返回列表（引用已失效，留在详情会显示幽灵数据）
    if (detailTodo.value?.id === todo.id) {detailTodo.value = null}
  } catch {
    // ignore
  }
}

async function startDragging() {
  try {
    // Tauri 原生拖拽：无需窗口焦点即可跨应用拖动
    await getCurrentWindow().startDragging()
  } catch { /* non-Tauri env */ }
}

async function setWindowSize(w: number, h: number) {
  try {
    await getCurrentWindow().setSize(new LogicalSize(w, h))
  } catch { /* non-Tauri env */ }
}

async function setMinSize(w: number, h: number) {
  try {
    await getCurrentWindow().setMinSize(new LogicalSize(w, h))
  } catch { /* non-Tauri env */ }
}

// 展开模式：标题栏按下立即触发原生拖拽（无需焦点，跨应用可用）
// 鼠标抬起时若未拖动，则视为点击 → 折叠为小球
function onTitleMouseDown(e: MouseEvent) {
  if (e.button !== 0) {return}
  const target = e.target as HTMLElement
  // 置顶按钮有自己的 click 处理，不参与折叠/拖拽
  if (target.closest('button')) {return}

  const startX = e.clientX
  const startY = e.clientY
  const startTime = Date.now()
  startDragging()

  const onUp = (ev: MouseEvent) => {
    window.removeEventListener('mouseup', onUp)
    const dx = Math.abs(ev.clientX - startX)
    const dy = Math.abs(ev.clientY - startY)
    const dt = Date.now() - startTime
    // 移动距离很小且时间很短 → 视为点击 → 折叠
    if (dx < CLICK_THRESHOLD_PX && dy < CLICK_THRESHOLD_PX && dt < CLICK_THRESHOLD_MS) {
      collapsed.value = true
    }
  }
  window.addEventListener('mouseup', onUp)
}

// 小球模式：mousedown 立即触发原生拖拽（跨应用无需焦点）
// 同时记录起点，用全局 mouseup 判定是否为点击（没拖动就展开）
// 原理：startDragging 是原生级别，若用户只是点击没移动，鼠标抬起后 JS 的 mouseup 仍会触发
function onBallMouseDown(e: MouseEvent) {
  if (e.button !== 0) {return}
  const startX = e.clientX
  const startY = e.clientY
  const startTime = Date.now()

  // 立即启动原生拖拽 —— Tauri 的 startDragging 会在用户真正移动时拖动窗口
  // 若用户只是点击没移动，鼠标抬起后返回，不影响后续 mouseup 判定
  startDragging()

  const onUp = (ev: MouseEvent) => {
    window.removeEventListener('mouseup', onUp)
    const dx = Math.abs(ev.clientX - startX)
    const dy = Math.abs(ev.clientY - startY)
    const dt = Date.now() - startTime
    // 移动距离很小且时间很短 → 视为点击 → 展开
    if (dx < CLICK_THRESHOLD_PX && dy < CLICK_THRESHOLD_PX && dt < CLICK_THRESHOLD_MS) {
      collapsed.value = false
    }
  }
  window.addEventListener('mouseup', onUp)
}

// Watch collapsed state and resize window
// 收起成球时退出详情视图：下次展开直接见列表
watch(collapsed, (c) => { if (c) {detailTodo.value = null} })
watch(collapsed, applyWindowSize)

/** 按当前形态设置窗口尺寸：球 56×56，展开 340×500 */
async function applyWindowSize() {
  if (collapsed.value) {
    await setMinSize(BALL_SIZE, BALL_SIZE)
    await setWindowSize(BALL_SIZE, BALL_SIZE)
  } else {
    await setWindowSize(EXPANDED_WIDTH, EXPANDED_HEIGHT)
    await setMinSize(EXPANDED_WIDTH, EXPANDED_HEIGHT)
  }
}

/** 完全关闭悬浮待办窗口（可从主窗口侧边栏重新打开） */
async function closeWindow() {
  try {
    await getTauriAPI().closeFloatingTodo()
  } catch {
    /* 非 Tauri 环境（浏览器预览）忽略 */
  }
}

async function togglePin() {
  pinned.value = !pinned.value
  try {
    await getTauriAPI().setFloatingTodoPinned(pinned.value)
  } catch {
    pinned.value = !pinned.value
  }
}

let unlistenTodos: (() => void) | null = null

onMounted(async () => {
  // 透明窗口：清除 body 默认背景，让圆角外区域显示桌面
  document.documentElement.style.background = 'transparent'
  document.body.style.background = 'transparent'
  // 按默认形态（小球）设置窗口尺寸，避免一开始 340×500 闪一下
  applyWindowSize()
  loadTodos()
  try {
    const raw = await getTauriAPI().getProjects?.(true) || []
    projects.value = raw as Project[]
  } catch { /* ignore */ }
  const htmlTheme = document.documentElement.getAttribute('data-theme')
  if (htmlTheme) {theme.value = htmlTheme}
  unlistenTodos = await getTauriAPI().onTodosChanged(() => loadTodos()).catch(() => null)
})

onUnmounted(() => {
  unlistenTodos?.()
})
</script>

<style scoped>
/* 悬浮窗是透明无边框窗口：整条祖先链都必须无底色，
   否则 WebView 默认白底会在球的圆角外露出方块（曾出现「球后面有白方块+灰边框」）。 */
.floating-todo-panel {
  background: transparent;
  padding: 0;
  margin: 0;
}
/* 尺寸锁定只属于球模式：展开模式是 340×500，
   若在基础类锁 56×56 会把展开面板裁得只剩标题（已踩坑） */
.floating-todo-panel.ball-mode {
  background: transparent;
  overflow: visible;
  width: 56px;
  height: 56px;
}
.expanded-wrapper {
  border-radius: 12px;
  overflow: hidden;
  box-shadow: 0 4px 24px rgba(0,0,0,0.15);
}

/* 悬浮球：深色背景 + 白色对勾，任何主题下都清晰可见 */
.ball {
  /* 绝对定位铺满窗口，避免普通流下被祖先容器的 padding/对齐挤偏而露出白底 */
  position: absolute;
  inset: 0;
  width: 56px;
  height: 56px;
  border-radius: 50%;
  /* 微渐变 + 内高光，避免纯平色显得廉价 */
  background:
    radial-gradient(circle at 32% 28%, rgba(255,255,255,0.28), transparent 58%),
    linear-gradient(150deg, #4b8ef7, #2563eb 55%, #1e40af);
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: grab !important;
  user-select: none;
  /* 无外阴影：老板明确要求"不要边框"——任何 box-shadow 在球外都会被看成描边。
     立体感全部由球内渐变/高光表达。 */
  transition: transform 0.16s ease;
}
.ball:hover {
  background:
    radial-gradient(circle at 32% 28%, rgba(255,255,255,0.38), transparent 62%),
    linear-gradient(150deg, #5596ff, #2b6cf0 55%, #1e46c0);
}
.ball:active {
  cursor: grabbing !important;
  transform: scale(0.97);
}
.ball-icon {
  color: #ffffff;
  pointer-events: none;
  filter: drop-shadow(0 1px 1px rgba(15, 23, 42, 0.25));
}
/* 角标：右上角内嵌的小圆点，白底蓝字（必须留在球内，窗口仅 56×56 会裁掉溢出部分） */
.ball-badge {
  position: absolute;
  top: 3px;
  right: 3px;
  min-width: 17px;
  height: 17px;
  border-radius: 9px;
  background: #ffffff;
  color: #1d4ed8;
  font-size: 10px;
  font-weight: 700;
  line-height: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0 4px;
  pointer-events: none;
}

.todo-list {
  scrollbar-width: thin;
}
.todo-item:active {
  transform: scale(0.98);
}
</style>
