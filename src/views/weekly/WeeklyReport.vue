<template>
  <div class="w-full max-w-full">
    <PageHeader :title="$t('report.title')" eyebrow="报告" subtitle="按周 / 月 / 自定义区间汇总项目投入">
      <template #actions>
        <div class="flex gap-3 items-end flex-wrap">
          <ReportConfig
            ref="reportConfigRef"
            :initial-range="selectedRange"
            :initial-start-date="startDate"
            :initial-end-date="endDate"
            @range-change="onRangeChange"
            @date-change="onCustomDateChange"
          />
          <ReportActions
            :generating="generating"
            :report-data="reportData"
            @generate="generateReport"
            @export-markdown="exportMarkdown"
            @export-word="exportWord"
          />
        </div>
      </template>
    </PageHeader>

    <div role="tablist" class="tabs tabs-bordered mb-5">
      <button role="tab" class="tab" :class="{ 'tab-active': activeTab === 'current' }" @click="activeTab = 'current'">当前周报</button>
      <button role="tab" class="tab" :class="{ 'tab-active': activeTab === 'history' }" @click="activeTab = 'history'; loadHistory()">历史周报</button>
    </div>

    <template v-if="activeTab === 'current'">
      <ReportContent :report-data="reportData" :get-project-name="getProjectName" :format-date="formatDate" />
    </template>

    <template v-if="activeTab === 'history'">
      <div class="mb-5">
        <div v-if="historyLoading" class="text-center py-10 text-base-content/60">加载中...</div>
        <div v-else-if="historyReports.length === 0" class="text-center py-10 text-base-content/60">暂无历史周报</div>
        <div v-else class="flex flex-col gap-2">
          <div
            v-for="report in historyReports"
            :key="report.id"
            class="flex justify-between items-center py-3 px-4 bg-base-100 border border-base-content/10 rounded-lg cursor-pointer transition-all duration-200 hover:border-primary hover:bg-primary/10"
            :class="{ 'border-primary bg-primary/10': selectedHistoryId === report.id }"
            @click="loadHistoryReport(report.id)"
          >
            <div class="flex flex-col gap-1">
              <span class="font-medium text-base-content">{{ formatDate(report.weekStart) }} ~ {{ formatDate(report.weekEnd) }}</span>
              <span class="text-xs text-base-content/60">创建于 {{ formatDateTime(report.createdAt) }}</span>
            </div>
            <button class="btn btn-outline btn-primary btn-xs" @click.stop="loadHistoryReport(report.id)">查看</button>
          </div>
        </div>
      </div>
      <div v-if="historyReportData" class="mt-5">
        <div class="flex justify-between items-center mb-4">
          <h3 class="text-base-content m-0">周报详情: {{ formatDate(historyReportData.startDate) }} ~ {{ formatDate(historyReportData.endDate) }}</h3>
          <button class="btn btn-ghost" @click="restoreFromHistory">恢复到当前视图</button>
        </div>
        <ReportContent :report-data="historyReportData" :get-project-name="getProjectName" :format-date="formatDate" />
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'WeeklyReport' })
import { ref, onMounted, onBeforeUnmount } from 'vue'
import { useI18n } from 'vue-i18n'
import { useToast } from '../../composables/useToast'
import { useErrorHandler } from '../../composables/useErrorHandler'
import { getTauriAPI } from '../../utils/tauri-api'
import ReportConfig from './ReportConfig.vue'
import ReportContent from './ReportContent.vue'
import ReportActions from './ReportActions.vue';
import type { Project } from '../../types'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import PageHeader from '@/components/ui/PageHeader.vue'

const { t } = useI18n()
const toast = useToast()
const { handleError } = useErrorHandler()

const tauri = getTauriAPI()

const reportConfigRef = ref(null)
const selectedRange = ref('thisWeek')
const startDate = ref('')
const endDate = ref('')
const generating = ref(false)
const reportData = ref<Record<string, any> | undefined>(undefined)
const projects = ref<Project[]>([])

const activeTab = ref('current')
const historyReports = ref<any[]>([])
const historyLoading = ref(false)
const selectedHistoryId = ref(null)
const historyReportData = ref<Record<string, any> | undefined>(undefined)

const calculateDateRange = (range: string) => {
  const today = new Date()
  switch (range) {
    case 'thisWeek': {
      const thisMonday = new Date(today)
      thisMonday.setDate(today.getDate() - today.getDay() + (today.getDay() === 0 ? -6 : 1))
      thisMonday.setHours(0, 0, 0, 0)
      const thisSunday = new Date(thisMonday)
      thisSunday.setDate(thisMonday.getDate() + 6)
      thisSunday.setHours(23, 59, 59, 999)
      return { start: thisMonday, end: thisSunday }
    }
    case 'lastWeek': {
      const lastMonday = new Date(today)
      lastMonday.setDate(today.getDate() - today.getDay() + (today.getDay() === 0 ? -13 : -6))
      lastMonday.setHours(0, 0, 0, 0)
      const lastSunday = new Date(lastMonday)
      lastSunday.setDate(lastMonday.getDate() + 6)
      lastSunday.setHours(23, 59, 59, 999)
      return { start: lastMonday, end: lastSunday }
    }
    default:
      return { start: new Date(startDate.value), end: new Date(endDate.value) }
  }
}

const formatDate = (date: any) => {
  if (!date) {return ''}
  const d = new Date(date)
  return d.toLocaleDateString('zh-CN')
}

const formatDateTime = (date: any) => {
  if (!date) {return ''}
  const d = new Date(date)
  return d.toLocaleString('zh-CN')
}

const getProjectName = (projectId: string) => {
  const project = projects.value.find((p) => p.id === projectId)
  return project ? project.name : t('report.unassignedTasks')
}

const generateReport = async () => {
  generating.value = true
  try {
    projects.value = (await tauri.getProjects(true)) || []
    const range = calculateDateRange(selectedRange.value)
    const allTodos = (await tauri.getTodos()) || []

    const completedTasks = allTodos.filter(
      (todo: any) => todo.completed && new Date(todo.completedAt) >= range.start && new Date(todo.completedAt) <= range.end
    )
    const activeTasks = allTodos.filter(
      (todo: any) => !todo.completed && new Date(todo.updatedAt) >= range.start && new Date(todo.updatedAt) <= range.end
    )
    const nextWeekPlan = allTodos.filter(
      (todo: any) =>
        !todo.completed && todo.dueDate &&
        new Date(todo.dueDate) > range.end &&
        new Date(todo.dueDate) <= new Date(range.end.getTime() + 7 * 24 * 60 * 60 * 1000)
    )

    const projectStatsMap = new Map()
    const weeklyWorkMap = new Map()
    const nextWeekPlanMap = new Map()

    for (const task of completedTasks) {
      const projectId = task.projectId || 'unassigned'
      if (!weeklyWorkMap.has(projectId)) {weeklyWorkMap.set(projectId, [])}
      weeklyWorkMap.get(projectId).push(task)
      if (!projectStatsMap.has(projectId)) {
        projectStatsMap.set(projectId, { projectId, daysActive: new Set().add(new Date(task.completedAt).toDateString()) })
      } else {
        projectStatsMap.get(projectId).daysActive.add(new Date(task.completedAt).toDateString())
      }
    }
    for (const task of activeTasks) {
      const projectId = task.projectId || 'unassigned'
      if (!weeklyWorkMap.has(projectId)) {weeklyWorkMap.set(projectId, [])}
      weeklyWorkMap.get(projectId).push(task)
      if (!projectStatsMap.has(projectId)) {
        projectStatsMap.set(projectId, { projectId, daysActive: new Set().add(new Date(task.updatedAt).toDateString()) })
      } else {
        projectStatsMap.get(projectId).daysActive.add(new Date(task.updatedAt).toDateString())
      }
    }
    for (const task of nextWeekPlan) {
      const projectId = task.projectId || 'unassigned'
      if (!nextWeekPlanMap.has(projectId)) {nextWeekPlanMap.set(projectId, [])}
      nextWeekPlanMap.get(projectId).push(task)
    }

    const projectStats = Array.from(projectStatsMap.values()).map((stat: any) => ({ ...stat, daysActive: stat.daysActive.size }))

    reportData.value = {
      startDate: range.start,
      endDate: range.end,
      completedTasks,
      projects: projects.value,
      projectStats,
      weeklyWork: Object.fromEntries(weeklyWorkMap),
      nextWeekPlan: Object.fromEntries(nextWeekPlanMap),
      gitCommits: [],
    }

    await saveReportToDatabase(reportData.value)
  } catch (error) {
    handleError(error, { context: '生成周报', showToast: true })
  } finally {
    generating.value = false
  }
}

const saveReportToDatabase = async (data: any) => {
  try {
    const content = JSON.stringify(data, (key, val) => {
      if (val instanceof Date) {return val.toISOString()}
      return val
    })
    await tauri.saveWeeklyReport({
      weekStart: data.startDate instanceof Date ? data.startDate.toISOString() : data.startDate,
      weekEnd: data.endDate instanceof Date ? data.endDate.toISOString() : data.endDate,
      content,
    })
    toast.success('周报已自动保存')
  } catch (error) {
    console.error('Failed to auto-save weekly report:', error)
  }
}

const loadHistory = async () => {
  historyLoading.value = true
  try {
    const reports = await tauri.getWeeklyReports()
    historyReports.value = Array.isArray(reports) ? reports : []
  } catch (error) {
    handleError(error, { context: '加载历史周报', showToast: true })
  } finally {
    historyLoading.value = false
  }
}

const loadHistoryReport = async (id: any) => {
  try {
    const report = await tauri.getWeeklyReport(String(id))
    if (report) {
      selectedHistoryId.value = id
      const parsedData = typeof report.content === 'string' ? JSON.parse(report.content) : (report as any).data || report.content
      if (parsedData.startDate) {parsedData.startDate = new Date(parsedData.startDate)}
      if (parsedData.endDate) {parsedData.endDate = new Date(parsedData.endDate)}
      historyReportData.value = parsedData
    }
  } catch (error) {
    handleError(error, { context: '加载周报详情', showToast: true })
  }
}

const restoreFromHistory = () => {
  if (historyReportData.value) {
    reportData.value = { ...historyReportData.value }
    activeTab.value = 'current'
    toast.success('已从历史周报恢复')
  }
}

const onRangeChange = (range: string) => {
  selectedRange.value = range
  if (range !== 'custom') {generateReport()}
}

const onCustomDateChange = ({ start, end }: { start: string; end: string }) => {
  startDate.value = start
  endDate.value = end
  if (selectedRange.value === 'custom' && start && end) {generateReport()}
}

/**
 * 生成**文件名安全**的日期串（`2026-10-12`）。
 *
 * ⚠️ 不能拿 `formatDate()` 的结果当文件名：那个函数把 `-` 换成 `/`
 * 是为了**界面显示**（`2026/10/12`），而 `/` 在文件名里是**路径分隔符**。
 * 浏览器实测（2026-10-15）：Word/Markdown 导出的下载名是
 * `weekly_report_2026/10/12_2026/10/18.doc` —— 含两个 `/`，
 * 浏览器会把 `weekly_report_2026` 当目录、后面的当文件名，
 * 实际落盘名与预期不符（部分平台直接失败）。
 */
// 先走 `formatDate` 拿**本地**日期（与界面显示完全一致），再把 `/` 换成 `-`。
// ⚠️ 不要用 `String(v).slice(0, 10)`：`weekStart` 存的是 UTC ISO
//   （`2026-10-11T16:00:00.000Z`），截前 10 位会得到 **UTC 日期 10-11**，
//   而界面显示的是**本地日期 10-12** —— 文件名与用户看到的对不上。
const fileDate = (v: any) => formatDate(v).replace(/\//g, '-')

const exportMarkdown = () => {
  if (!reportData.value) {return}
  let markdown = `# 周报\n\n`
  const data = reportData.value as any
  markdown += `**时间范围**: ${formatDate(data.startDate)} 至 ${formatDate(data.endDate)}\n\n`
  markdown += `## 项目统计表\n\n| 项目 | 耗时天数 |\n| --- | --- |\n`
  for (const stat of data.projectStats) {markdown += `| ${getProjectName(stat.projectId)} | ${stat.daysActive} |\n`}
  markdown += `\n## 本周工作总结\n\n`
  for (const [projectId, tasks] of Object.entries(data.weeklyWork)) {
    markdown += `### ${getProjectName(projectId)}\n\n`
    for (const task of tasks as any[]) {markdown += `- ${task.text}\n`}
    markdown += `\n`
  }
  markdown += `## 下周工作计划\n\n`
  for (const [projectId, tasks] of Object.entries(data.nextWeekPlan)) {
    markdown += `### ${getProjectName(projectId)}\n\n`
    for (const task of tasks as any[]) {markdown += `- ${task.text}\n`}
    markdown += `\n`
  }
  const blob = new Blob([markdown], { type: 'text/markdown' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = `weekly_report_${fileDate(data.startDate)}_${fileDate(data.endDate)}.md`
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
}

const exportWord = () => {
  // 后端无 export_word_report 命令，改用前端生成 HTML 包装的 .doc（Word 可直接打开）
  if (!reportData.value) {return}
  const data = reportData.value as any
  const esc = (s: any) => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!)
  let rows = ''
  for (const stat of data.projectStats) {
    rows += `<tr><td>${esc(getProjectName(stat.projectId))}</td><td>${esc(stat.daysActive)}</td></tr>`
  }
  let workHtml = ''
  for (const [projectId, tasks] of Object.entries(data.weeklyWork)) {
    workHtml += `<h3>${esc(getProjectName(projectId))}</h3><ul>`
    for (const task of tasks as any[]) {workHtml += `<li>${esc(task.text)}</li>`}
    workHtml += `</ul>`
  }
  let planHtml = ''
  for (const [projectId, tasks] of Object.entries(data.nextWeekPlan)) {
    planHtml += `<h3>${esc(getProjectName(projectId))}</h3><ul>`
    for (const task of tasks as any[]) {planHtml += `<li>${esc(task.text)}</li>`}
    planHtml += `</ul>`
  }
  const html = `<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:w="urn:schemas-microsoft-com:office:word"><head><meta charset="utf-8"><title>周报</title></head><body><h1>周报</h1><p><b>时间范围</b>: ${esc(formatDate(data.startDate))} 至 ${esc(formatDate(data.endDate))}</p><h2>项目统计表</h2><table border="1" cellspacing="0" cellpadding="4"><tr><th>项目</th><th>耗时天数</th></tr>${rows}</table><h2>本周工作总结</h2>${workHtml}<h2>下周工作计划</h2>${planHtml}</body></html>`
  const blob = new Blob(['\ufeff', html], { type: 'application/msword' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = `weekly_report_${fileDate(data.startDate)}_${fileDate(data.endDate)}.doc`
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
  toast.success('Word文档已导出')
}

let unlistenDataChanged: (() => void) | undefined

onMounted(async () => {
  const range = calculateDateRange('thisWeek')
  startDate.value = range.start.toISOString().split('T')[0]
  endDate.value = range.end.toISOString().split('T')[0]
  await generateReport()

  try {
    const cb = ({ type }: any) => {
      if (type === 'todos' || type === 'projects') {generateReport()}
    }
    unlistenDataChanged = await tauri.onDataChanged(cb)
  } catch {}
})

onBeforeUnmount(() => {
  unlistenDataChanged?.()
})
</script>
