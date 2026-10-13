<template>
  <div class="flex flex-col gap-3">
    <!-- 工具栏 -->
    <div class="flex items-center justify-between">
      <div class="text-xs text-base-content/60">
        共 {{ logs.length }} 个日志登记
        <span class="ml-2 text-base-content/40">登记 access/error 日志路径后可实时 tail 或下载</span>
      </div>
      <button @click="openAddDialog" class="btn btn-primary btn-sm">
        <SvgIcon name="plus" size="12" /> 新增日志
      </button>
    </div>

    <!-- 列表 -->
    <div v-if="loading" class="py-8 text-center text-sm text-base-content/50">加载中…</div>
    <div v-else-if="logs.length === 0" class="py-12 text-center text-sm text-base-content/40">
      <SvgIcon name="file" size="32" class="mx-auto mb-2 opacity-40" />
      <div>暂无日志登记</div>
      <div class="mt-1 text-xs">例如 /var/log/nginx/access.log 或 /var/log/nginx/error.log</div>
    </div>
    <div v-else class="overflow-x-auto rounded-lg border border-base-content/10">
      <table class="table table-zebra table-xs">
        <thead>
          <tr>
            <th>名称</th>
            <th class="text-center">类型</th>
            <th>路径</th>
            <th>服务器</th>
            <th class="w-32 text-center">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="l in logs" :key="l.id">
            <td class="font-medium">{{ l.name }}</td>
            <td class="text-center">
              <span class="badge badge-sm" :class="l.logType === 'error' ? 'badge-error' : 'badge-ghost'">
                {{ l.logType === 'error' ? 'error' : l.logType === 'custom' ? 'custom' : 'access' }}
              </span>
            </td>
            <td class="text-xs font-mono text-base-content/70 truncate max-w-[240px]" :title="l.path">{{ l.path }}</td>
            <td class="text-xs">
              <span v-if="l.serverId" class="font-mono">{{ serverLabel(l.serverId) }}</span>
              <span v-else class="text-base-content/40">跟随预设</span>
            </td>
            <td class="text-center">
              <div class="flex items-center justify-center gap-0.5">
                <button @click="onTail(l)" class="btn btn-ghost btn-xs btn-square text-primary" title="实时 tail">
                  <SvgIcon name="play" size="12" />
                </button>
                <button @click="onDownload(l)" class="btn btn-ghost btn-xs btn-square" title="下载日志文件">
                  <SvgIcon name="download" size="12" />
                </button>
                <button @click="openEditDialog(l)" class="btn btn-ghost btn-xs btn-square" title="编辑">
                  <SvgIcon name="pencil" size="12" />
                </button>
                <button @click="onDelete(l.id)" class="btn btn-ghost btn-xs btn-square text-error" title="删除登记">
                  <SvgIcon name="x" size="12" />
                </button>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <!-- 新增/编辑弹窗 -->
    <div v-if="showDialog" class="modal modal-open">
      <div class="modal-box relative max-w-lg">
        <button @click="closeDialog" class="absolute top-3 right-3 btn btn-ghost btn-sm btn-square rounded-full" title="关闭"><SvgIcon name="x" size="16" /></button>
        <h3 class="font-bold text-lg">{{ editing ? '编辑日志登记' : '新增日志登记' }}</h3>

        <div class="flex flex-col gap-2 mt-3">
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">名称</label>
            <input v-model="form.name" placeholder="例如：站点 access 日志" class="input input-sm input-bordered w-full" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">日志路径</label>
            <textarea
              v-model="form.path"
              rows="2"
              placeholder="/var/log/nginx/access.log"
              class="textarea textarea-bordered w-full font-mono text-xs"
            ></textarea>
            <span class="text-xs text-base-content/50">多个路径可每行一个，tail 时会同时跟随</span>
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">类型</label>
            <select v-model="form.logType" class="select select-sm select-bordered w-full">
              <option value="access">access</option>
              <option value="error">error</option>
              <option value="custom">custom</option>
            </select>
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">服务器</label>
            <select v-model="form.serverId" class="select select-sm select-bordered w-full">
              <option value="">跟随预设绑定的服务器</option>
              <option v-for="s in servers" :key="s.id" :value="s.id">{{ s.name || s.host }}</option>
            </select>
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">描述</label>
            <textarea v-model="form.descr" rows="2" placeholder="可选" class="textarea textarea-bordered w-full text-xs"></textarea>
          </div>
        </div>

        <div class="modal-action">
          <button @click="closeDialog" class="btn btn-ghost btn-sm">取消</button>
          <button @click="onSave" :disabled="!form.name || !form.path || saving" class="btn btn-primary btn-sm">
            {{ saving ? '保存中…' : '保存' }}
          </button>
        </div>
      </div>
    </div>

    <!-- 实时 tail 弹窗 -->
    <div v-if="showTail" class="modal modal-open">
      <div class="modal-box relative max-w-4xl w-full max-h-[88vh]">
        <button @click="closeTail" class="absolute top-3 right-3 btn btn-ghost btn-sm btn-square rounded-full" title="关闭"><SvgIcon name="x" size="16" /></button>
        <h3 class="font-bold text-lg flex items-center gap-2">
          <SvgIcon name="file" size="14" /> {{ tailTitle }}
          <span v-if="tailLines.length" class="badge badge-sm badge-ghost">{{ tailLines.length }} 行</span>
        </h3>

        <div class="mt-3 rounded-lg bg-base-300/70 p-3">
          <div
            ref="tailBox"
            @scroll="onTailScroll"
            class="h-[55vh] overflow-y-auto font-mono text-xs text-base-content/90 whitespace-pre-wrap break-all"
          >
            <div v-if="tailLines.length === 0" class="text-base-content/40">等待输出…</div>
            <div v-for="(line, i) in tailLines" :key="i">{{ line }}</div>
          </div>
        </div>

        <!-- 吸底逻辑：用户上翻时暂停自动跟随（与 DeployPanel 一致） -->
        <div v-if="tailUserScrolledUp" class="mt-2 flex justify-center">
          <button @click="scrollTailToBottom" class="btn btn-xs btn-primary">
            <SvgIcon name="chevron-down" size="12" /> 回到底部
          </button>
        </div>

        <div class="modal-action">
          <button @click="onClearTail" class="btn btn-ghost btn-sm">清空显示</button>
          <button @click="closeTail" class="btn btn-primary btn-sm">停止并关闭</button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, onUnmounted, watch, nextTick } from 'vue'
import { getTauriAPI, isTauri } from '../../utils/tauri-api'
import { useToast } from '../../composables/useToast'
import SvgIcon from '@/components/ui/SvgIcon.vue'
// confirm 走跨端封装：Web 端没有 Tauri 运行时，直接用 plugin-dialog
// 会静默失败（点了没反应）—— 详见 src/utils/confirmDialog.ts 的注释。
import { confirmDialog, saveDialog } from '@/utils/confirmDialog'

const props = defineProps<{ presetId: string }>()

const toast = useToast()
const api = getTauriAPI()
const loading = ref(false)
const saving = ref(false)
const showDialog = ref(false)
const editing = ref<any>(null)

const logs = ref<any[]>([])
const servers = ref<any[]>([])

const form = ref({
  id: '',
  presetId: '',
  name: '',
  path: '',
  logType: 'access',
  descr: '',
  serverId: '',
  sort: 0,
  createdAt: '',
})

// ---------- 实时 tail ----------
const showTail = ref(false)
const tailTitle = ref('')
const tailLines = ref<string[]>([])
const tailBox = ref<HTMLElement | null>(null)
const tailUserScrolledUp = ref(false)

let streamId = ''
let unlistenLine: (() => void) | null = null
let unlistenEnd: (() => void) | null = null
let unlistenErr: (() => void) | null = null
const MAX_TAIL_LINES = 5000

/// tail 会话令牌。
///
/// 必要性：onTail 内有多个 await（建命令、挂监听、启动流）。若用户在 await
/// 期间关闭弹窗，closeTail 时 streamId 仍为空、监听器仍为 null，什么都清不掉；
/// 而 onTail 会继续往下走并**启动一条没人会停的流**——远端 SSH 连接与三个
/// 事件监听器永久泄漏，且 UI 已不可见。
/// 每次开启/关闭都推进令牌；await 之后校验令牌未变才继续，否则自行清理。
let tailSession = 0

/// 摘掉已注册的事件监听器（幂等）
function detachTailListeners() {
  unlistenLine?.(); unlistenLine = null
  unlistenEnd?.(); unlistenEnd = null
  unlistenErr?.(); unlistenErr = null
}

function serverLabel(id: string) {
  const s = servers.value.find(x => x.id === id)
  return s ? (s.name || s.host) : id
}

async function loadLogs() {
  if (!props.presetId) { return }
  loading.value = true
  try {
    const result = await api.getNginxLogsByPreset(props.presetId)
    const list = result?.data ?? result ?? []
    logs.value = Array.isArray(list) ? list : []
  } catch (e: any) {
    toast.error('加载日志登记失败: ' + (e?.message || e))
  } finally {
    loading.value = false
  }
}

async function loadServers() {
  try {
    const list = await api.getAllServers()
    servers.value = Array.isArray(list) ? list : []
  } catch {
    servers.value = []
  }
}

function resetForm() {
  form.value = {
    id: crypto.randomUUID(),
    presetId: props.presetId,
    name: '',
    path: '',
    logType: 'access',
    descr: '',
    serverId: '',
    sort: 0,
    createdAt: new Date().toISOString(),
  }
}

function openAddDialog() {
  editing.value = null
  resetForm()
  showDialog.value = true
}

function openEditDialog(l: any) {
  editing.value = l
  form.value = { ...l }
  showDialog.value = true
}

function closeDialog() {
  showDialog.value = false
  editing.value = null
}

async function onSave() {
  saving.value = true
  try {
    const payload = {
      id: form.value.id,
      presetId: props.presetId,
      name: form.value.name,
      path: form.value.path,
      logType: form.value.logType,
      descr: form.value.descr,
      serverId: form.value.serverId,
      sort: form.value.sort || 0,
      createdAt: form.value.createdAt,
    }
    if (editing.value) {
      await api.updateNginxLog(payload)
      toast.success('已更新')
    } else {
      await api.addNginxLog(payload)
      toast.success('已添加')
    }
    closeDialog()
    await loadLogs()
  } catch (e: any) {
    toast.error('保存失败: ' + (e?.message || e))
  } finally {
    saving.value = false
  }
}

async function onDelete(id: string) {
  const proceed = await confirmDialog('确定删除该日志登记？\n（仅删除登记，不会删除服务器上的日志文件）', {
    title: '删除确认',
    kind: 'warning',
  })
  if (!proceed) { return }
  try {
    await api.deleteNginxLog(id)
    toast.success('已删除')
    await loadLogs()
  } catch (e: any) {
    toast.error('删除失败: ' + (e?.message || e))
  }
}

/// 下载日志文件：先选保存位置，再用既有的 SFTP 下载命令
async function onDownload(l: any) {
  try {
    const resolved = await api.resolveNginxLogServer(l.id)
    const data = resolved?.data ?? resolved
    if (resolved?.success === false) {
      toast.error((resolved?.error || '无法解析服务器') as string)
      return
    }
    const serverId = data?.resolvedServerId as string
    const remotePath = (l.path || '').split('\n')[0].trim()
    if (!remotePath) {
      toast.error('未设置日志路径')
      return
    }

    const fileName = remotePath.split('/').pop() || 'nginx.log'
    // Web 端拿不到本地绝对路径（下载链路是「服务器直接写到该路径」），
    // 必须明确告知，否则表现为「点了没反应」。
    if (!isTauri()) {
      toast.warning('浏览器模式不支持按本地路径下载远端日志，请在桌面端使用，或直接在页面查看日志')
      return
    }
    const target = await saveDialog({ defaultPath: fileName, title: '保存日志文件' })
    if (!target) { return }

    const result = await api.downloadFile(serverId, remotePath, target)
    if (result?.success === false) {
      toast.error((result?.error || '下载失败') as string)
    } else {
      toast.success('日志已下载')
    }
  } catch (e: any) {
    toast.error('下载失败: ' + (e?.message || e))
  }
}

/// 实时 tail：复用既有的 logs_start_stream + logs:line 事件
async function onTail(l: any) {
  // 开启新会话即令旧会话作废（重复点击/切换日志时不会残留旧流）
  const session = ++tailSession
  try {
    const built = await api.buildNginxLogTailCmd(l.id, 200)
    if (session !== tailSession) { return }
    if (built?.success === false) {
      toast.error((built?.error || '无法启动 tail') as string)
      return
    }
    tailTitle.value = `${l.name}（${built.serverId}）`
    tailLines.value = []
    tailUserScrolledUp.value = false
    showTail.value = true
    // UUID 而非时间戳：同一毫秒打开两个 tail 不会碰撞导致串流
    streamId = `nginx-log-${l.id}-${crypto.randomUUID()}`

    // 事件监听必须在启动流之前挂好，避免丢首行
    unlistenLine = await api.onLogsLine((payload: any) => {
      if (payload?.streamId && payload.streamId !== streamId) { return }
      const text = payload?.line ?? ''
      tailLines.value.push(text)
      if (tailLines.value.length > MAX_TAIL_LINES) {
        tailLines.value.splice(0, tailLines.value.length - MAX_TAIL_LINES)
      }
      if (!tailUserScrolledUp.value) { void scrollTailToBottom() }
    })
    unlistenEnd = await api.onLogsServerEnd((payload: any) => {
      if (payload?.streamId && payload.streamId !== streamId) { return }
      tailLines.value.push(`— 连接结束（${payload?.serverId ?? ''}）—`)
    })
    unlistenErr = await api.onLogsError((payload: any) => {
      if (payload?.streamId && payload.streamId !== streamId) { return }
      tailLines.value.push(`✗ ${payload?.error ?? '未知错误'}`)
    })

    // 挂监听期间可能已被关闭/重开
    if (session !== tailSession) {
      detachTailListeners()
      return
    }

    const startingId = streamId
    const result = await api.logsStartStream({
      streamId: startingId,
      serverIds: [built.serverId],
      command: built.command,
    })

    // 启动期间被关闭：必须停掉刚启动的流，否则远端流与 SSH 连接永久泄漏
    if (session !== tailSession) {
      detachTailListeners()
      if (result?.success) {
        try { await api.logsStopStream(startingId) } catch { /* 已尽力清理 */ }
      }
      return
    }

    if (!result?.success) {
      toast.error(result?.error || '启动日志流失败')
      await closeTail()
    }
  } catch (e: any) {
    toast.error('启动 tail 失败: ' + (e?.message || e))
    detachTailListeners()
    if (session === tailSession) { await closeTail() }
  }
}

async function closeTail() {
  // 先推进令牌，让任何在途的 onTail 知道自己已作废并自行清理
  tailSession++
  showTail.value = false
  const stopping = streamId
  streamId = ''
  if (stopping) {
    try { await api.logsStopStream(stopping) } catch { /* 忽略停止失败 */ }
  }
  detachTailListeners()
  tailLines.value = []
  tailUserScrolledUp.value = false
}

function onClearTail() {
  tailLines.value = []
}

async function scrollTailToBottom() {
  tailUserScrolledUp.value = false
  await nextTick()
  const el = tailBox.value
  if (el) { el.scrollTop = el.scrollHeight }
}

function onTailScroll() {
  const el = tailBox.value
  if (!el) { return }
  const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 40
  tailUserScrolledUp.value = !atBottom
}

onUnmounted(() => {
  // 组件卸载要停流并摘监听，避免后台流残留
  void closeTail()
})

watch(() => props.presetId, () => { loadLogs() }, { immediate: true })
watch(() => props.presetId, () => { loadServers() }, { immediate: true })
</script>
