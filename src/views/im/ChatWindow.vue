<template>
  <div class="flex flex-col h-full bg-base-100 min-w-0">
    <!-- 顶部：对方名 + 在线态 -->
    <div class="flex items-center gap-2 px-3 md:px-4 py-2.5 border-b border-base-200 shrink-0 bg-base-100 z-10">
      <!-- 移动端返回按钮 -->
      <button
        class="md:hidden shrink-0 w-8 h-8 flex items-center justify-center rounded-lg hover:bg-base-200 text-base-content/70"
        title="返回会话列表"
        @click="emit('back')"
      >
        <SvgIcon name="chevronLeft" :size="18" />
      </button>
      <div class="flex items-center gap-2 min-w-0 flex-1">
        <div class="w-8 h-8 rounded-full shrink-0 flex items-center justify-center text-xs font-semibold"
          :class="peerOnline ? 'bg-success/15 text-success' : 'bg-base-200 text-base-content/60'">
          {{ (peer?.otherUserName || '?')[0]?.toUpperCase() }}
        </div>
        <div class="min-w-0">
          <div class="text-sm font-semibold text-base-content truncate">{{ peer?.otherUserName || '选择会话' }}</div>
          <div class="text-[10px] text-base-content/45" :class="peerOnline ? 'text-success' : ''">
            {{ peerOnline ? '在线' : '离线' }}
          </div>
        </div>
      </div>
    </div>

    <!-- 消息列表 -->
    <div ref="messagesRef" class="flex-1 overflow-y-auto px-3 md:px-4 py-3 flex flex-col gap-1.5 bg-base-200/40"
      @scroll="onScroll">
      <!-- 加载更多 -->
      <div v-if="loadingMore" class="text-center py-2 text-xs text-base-content/50">
        <span class="inline-block w-3 h-3 border-2 border-base-content/40 border-t-transparent rounded-full animate-spin align-middle mr-1.5"></span>
        加载历史消息...
      </div>
      <div v-if="noMore" class="text-center py-1 text-[11px] text-base-content/30">没有更多消息了</div>

      <!-- 读取失败：必须显示原因，不能伪装成「还没有消息」 -->
      <template v-if="loadError && messages.length === 0">
        <div class="flex-1 flex flex-col items-center justify-center gap-2 py-16 px-6 text-center">
          <SvgIcon name="alertTriangle" size="32" class="text-warning opacity-80" />
          <p class="text-xs m-0 text-base-content/70">聊天记录加载失败</p>
          <p class="text-[11px] m-0 text-base-content/45 break-all">{{ loadError }}</p>
          <button class="btn btn-xs btn-outline mt-1" @click="retryLoad()">重试</button>
        </div>
      </template>

      <template v-else-if="messages.length === 0 && !loadingMore">
        <div class="flex-1 flex flex-col items-center justify-center text-base-content/35 gap-2 py-16">
          <SvgIcon name="message" size="32" class="opacity-40" />
          <p class="text-xs m-0">发送第一条消息开始聊天</p>
        </div>
      </template>

      <!-- 消息气泡 -->
      <div v-for="m in messages" :key="m.id" class="flex w-full"
        :class="m.senderId === currentUserId ? 'justify-end' : 'justify-start'">
        <div class="max-w-[78%] md:max-w-[68%]">
          <div v-if="m.type === 'file'" class="rounded-2xl p-3 border"
            :class="m.senderId === currentUserId ? 'bg-primary text-primary-content border-primary' : 'bg-base-100 border-base-200'">
            <div class="flex items-center gap-2.5">
              <div class="w-9 h-9 rounded-lg shrink-0 flex items-center justify-center bg-base-content/10">
                <SvgIcon :name="isImageFile(m.fileName || m.content) ? 'image' : 'file'" size="17" />
              </div>
              <div class="min-w-0 flex-1">
                <div class="text-xs font-medium truncate" :class="isDesktop && getDl(m.fileId) ? 'cursor-pointer underline underline-offset-2' : ''"
                  :title="isDesktop && getDl(m.fileId) ? '点击打开' : ''"
                  @click.stop="isDesktop && getDl(m.fileId) && openLocally(getDl(m.fileId))">{{ m.fileName || fileLabel(m) }}</div>
                <div class="text-[10px] opacity-70 mt-0.5">{{ m.fileSize ? formatSize(m.fileSize) : '' }}</div>
                <div v-if="m.status" class="text-[10px] opacity-70">{{ m.status }}</div>
              </div>
              <!-- 已接收（桌面端已落盘）→ 打开 / 打开文件夹；未接收 → 下载 -->
              <template v-if="m.fileId && isDesktop && getDl(m.fileId)">
                <button class="btn btn-xs btn-ghost gap-1 shrink-0 hover:bg-primary-content/20"
                  title="打开文件" @click.stop="openLocally(getDl(m.fileId))">
                  <SvgIcon name="externalLink" size="13" />
                </button>
                <button class="btn btn-xs btn-ghost gap-1 shrink-0 hover:bg-primary-content/20"
                  title="打开文件夹" @click.stop="openFolderOf(getDl(m.fileId))">
                  <SvgIcon name="folder" size="13" />
                </button>
              </template>
              <button v-else-if="m.fileId" class="btn btn-xs btn-ghost gap-1 shrink-0"
                :title="'下载'" @click.stop="downloadFile(m)">
                <SvgIcon name="download" size="13" />
              </button>
            </div>
          </div>

          <div v-else class="px-3 py-2 rounded-2xl text-sm break-words whitespace-pre-wrap"
            :class="m.senderId === currentUserId
              ? 'bg-primary text-primary-content rounded-br-md'
              : 'bg-base-100 border border-base-200 rounded-bl-md'">
            {{ m.content }}
          </div>

          <div class="text-[10px] text-base-content/40 mt-0.5 px-1"
            :class="m.senderId === currentUserId ? 'text-right' : 'text-left'">
            {{ formatTime(m.createdAt) }}
            <span v-if="m.senderId === currentUserId && m.status === 'read'" class="ml-1 text-success">已读</span>
            <span v-else-if="m.senderId === currentUserId && m.status === 'sent'" class="ml-1 opacity-70">已送达</span>
          </div>
        </div>
      </div>
    </div>

    <!-- 上传进度条 -->
    <div v-if="uploadProgress !== null" class="px-4 py-2 border-t border-base-200 bg-base-100 shrink-0">
      <div class="flex items-center gap-2 text-xs text-base-content/70 mb-1">
        <SvgIcon name="file" size="12" />
        <span class="truncate">{{ uploadFileName }}</span>
        <span class="ml-auto shrink-0">{{ uploadProgress }}%</span>
      </div>
      <div class="w-full h-1.5 bg-base-200 rounded-full overflow-hidden">
        <div class="h-full bg-primary rounded-full transition-all duration-200" :style="{ width: uploadProgress + '%' }"></div>
      </div>
      <div class="flex justify-end mt-1.5">
        <button class="btn btn-ghost btn-xs text-error" @click="cancelUpload">取消</button>
      </div>
    </div>

    <!-- 输入区 -->
    <div class="px-3 py-2 border-t border-base-200 bg-base-100 shrink-0">
      <div class="flex items-end gap-2">
        <input
          v-model="draft"
          type="text"
          class="input input-bordered input-sm flex-1 min-w-0 text-sm"
          :placeholder="peer ? '输入消息…' : '请选择会话'"
          :disabled="!peer"
          @keyup.enter="sendText"
        />
        <button class="btn btn-ghost btn-sm btn-circle shrink-0" :title="'发送文件'" :disabled="!peer || uploading" @click="pickFile">
          <SvgIcon name="paperclip" size="16" />
        </button>
        <button class="btn btn-primary btn-sm gap-1 shrink-0" :disabled="!peer || !draft.trim() || uploading" @click="sendText">
          <SvgIcon name="send" size="13" /> 发送
        </button>
      </div>
      <input ref="fileInputRef" type="file" class="hidden" @change="onFilePicked" />
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, nextTick, onMounted, onUnmounted, watch } from 'vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { getTauriAPI, getToken, getImHttpBase, ensureImToken, isTauri } from '../../utils/tauri-api'

const props = defineProps<{
  peer: any | null                      // conversation object
  currentUserId: string
  onlineUsers: string[]
}>()
const emit = defineEmits<{ (e: 'refresh-conversations'): void; (e: 'mark-read', convId: string, msgId: string): void; (e: 'back'): void }>()

const api = getTauriAPI()
const messages = ref<any[]>([])
/** 消息读取失败原因。非空时界面显示错误而不是「发送第一条消息开始聊天」。 */
const loadError = ref('')
const draft = ref('')
const loadingMore = ref(false)
const noMore = ref(false)
const beforeId = ref<string | undefined>(undefined)
const messagesRef = ref<HTMLElement | null>(null)
const fileInputRef = ref<HTMLInputElement | null>(null)
const isScrolledToBottom = ref(true)

// 上传状态
const uploading = ref(false)
const uploadProgress = ref<number | null>(null)
const uploadFileName = ref('')
const uploadFileId = ref('')
let uploadCancelFlag = false

const peerOnline = computed(() => props.peer ? props.onlineUsers.includes(props.peer.otherUserId) : false)

// ===== 消息加载 =====
async function loadMessages(convId: string) {
  beforeId.value = undefined
  noMore.value = false
  messages.value = []
  // ★ 读取失败必须让用户看见，不能表现为「空白对话」。
  //   历史实现直接 await，抛错后界面停在空白且无提示
  //   （2026-11-26：与 LAN 对话框空白是同一类问题的两面）。
  let res: any
  try {
    res = await api.imGetMessages(convId, undefined, 50)
  } catch (e: any) {
    console.error('[IM] loadMessages failed', e)
    loadError.value = e?.message || String(e)
    return
  }
  loadError.value = ''
  messages.value = res?.messages ?? []
  if (res?.hasMore) beforeId.value = messages.value.length ? messages.value[messages.value.length - 1].id : undefined
  else noMore.value = true
  // 桌面端：历史里未接收的文件自动接收落盘（收完卡片变"打开"）
  if (isDesktop) {
    for (const m of messages.value) {
      if (m.type === 'file' && m.fileId && m.senderId !== props.currentUserId && !getDl(m.fileId)) {
        receiveFile(m).catch((e: any) => console.error('[IM] 自动接收失败', e))
      }
    }
  }
  nextTick(() => { isScrolledToBottom.value = true; scrollToBottom() })
  // 自动标记已读：最新一条对方消息
  const last = [...(res?.messages ?? [])].reverse().find((m: any) => m.senderId !== props.currentUserId)
  if (last) emit('mark-read', convId, last.id)
}

/** 重试加载当前会话消息。`peer` 可能为 null（会话被关闭/切换中），必须守卫，
 *  否则 `peer.id` 抛 TypeError（2026-11-26 回归审计 A7）。 */
function retryLoad() {
  const id = props.peer?.id
  if (!id) { loadError.value = ''; return }
  void loadMessages(id)
}

async function loadMore() {
  if (loadingMore.value || noMore.value || !props.peer || !beforeId.value) return
  loadingMore.value = true
  const prevHeight = messagesRef.value?.scrollHeight ?? 0
  // ★ 必须用 finally 复位 loadingMore：原实现在 catch 里直接 `return`，
  //   于是失败一次后 loadingMore 永久为 true → 上滑加载**彻底失效**
  //   （2026-11-26 回归审计 A6）。
  try {
    const res: any = await api.imGetMessages(props.peer.id, beforeId.value, 50)
    const older = res?.messages ?? []
    messages.value = [...older, ...messages.value]
    if (res?.hasMore && older.length) beforeId.value = older[0].id
    else noMore.value = true
    nextTick(() => {
      if (messagesRef.value) {
        messagesRef.value.scrollTop = messagesRef.value.scrollHeight - prevHeight
      }
    })
  } catch (e: any) {
    console.error('[IM] loadMore failed', e)
    loadError.value = e?.message || String(e)
  } finally {
    loadingMore.value = false
  }
}

function onScroll() {
  const el = messagesRef.value
  if (!el) return
  isScrolledToBottom.value = el.scrollHeight - el.scrollTop - el.clientHeight < 40
  if (el.scrollTop < 30) loadMore()
}

function scrollToBottom() {
  nextTick(() => {
    if (messagesRef.value) messagesRef.value.scrollTop = messagesRef.value.scrollHeight
  })
}

// ===== 发送文本 =====
async function sendText() {
  const content = draft.value.trim()
  if (!content || !props.peer) return
  draft.value = ''
  try {
    const data = await api.imSendMessage(props.peer.otherUserId, content)
    // 立即本地追加（后端已推送 im:message 给双方，此处防抖动快速显示）
    if (data?.message) {
      messages.value.push(data.message)
      scrollToBottom()
      emit('refresh-conversations')
    }
  } catch (e: any) {
    console.error('[IM] send failed', e)
    draft.value = content
  }
}

// ===== 文件传输 =====
function pickFile() {
  if (!props.peer || uploading.value) return
  fileInputRef.value?.click()
}

async function onFilePicked(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file || !props.peer) return
  await uploadFile(file)
}

async function uploadFile(file: File) {
  if (!props.peer) return
  if (file.size > 100 * 1024 * 1024) {
    alert('文件超过 100MB 上限')
    return
  }
  uploading.value = true
  uploadProgress.value = 0
  uploadFileName.value = file.name
  uploadCancelFlag = false

  try {
    // start
    const start = await api.imSendFileStart(props.peer.otherUserId, file.name, file.size, file.type || '')
    const fileId = start?.fileId || start?.data?.fileId
    if (!fileId) throw new Error('start 未返回 fileId: ' + JSON.stringify(start))
    uploadFileId.value = fileId

    // chunk：1MB
    const CHUNK = 1024 * 1024
    const totalChunks = Math.max(1, Math.ceil(file.size / CHUNK))
    for (let i = 0; i < totalChunks; i++) {
      if (uploadCancelFlag) { await api.imSendFileCancel(fileId); return }
      const slice = file.slice(i * CHUNK, Math.min((i + 1) * CHUNK, file.size))
      const buf = await slice.arrayBuffer()
      const b64 = arrayBufferToBase64(buf)
      await api.imSendFileChunk(fileId, i, b64)
      uploadProgress.value = Math.round(((i + 1) / totalChunks) * 100)
    }

    // complete：sha256
    const sha = await sha256File(file)
    const done = await api.imSendFileComplete(fileId, sha)
    if (done?.message) {
      messages.value.push(done.message)
      scrollToBottom()
      emit('refresh-conversations')
    }
  } catch (e: any) {
    console.error('[IM] upload failed', e)
    alert('文件发送失败: ' + (e?.message || e))
  } finally {
    uploading.value = false
    uploadProgress.value = null
    uploadFileId.value = ''
  }
}

async function cancelUpload() {
  uploadCancelFlag = true
  if (uploadFileId.value) {
    try { await api.imSendFileCancel(uploadFileId.value) } catch { /* ignore */ }
  }
}

// ===== 下载 / 接收 =====
// 已接收文件落盘记录（fileId → 本地路径），持久化；卡片据此显示「打开/打开文件夹」
const LS_DL_KEY = 'supertool_im_downloads'
function loadDlMap(): Record<string, string> {
  try { return JSON.parse(localStorage.getItem(LS_DL_KEY) || '{}') } catch { return {} }
}
function saveDl(fileId: string, path: string) {
  const m = loadDlMap(); m[fileId] = path
  localStorage.setItem(LS_DL_KEY, JSON.stringify(m))
}
function getDl(fileId: string): string {
  return loadDlMap()[fileId] || ''
}

const isDesktop = isTauri()

/** 接收文件到本机 im_received 目录（桌面端：调 im_receive_to_local；同机服务文件直接落盘） */
async function receiveFile(m: any): Promise<string> {
  const r = await api.imReceiveToFile(m.fileId, m.fileName || 'file')
  const path = r?.path
  if (!path) throw new Error(r?.error || '接收失败')
  saveDl(m.fileId, path)
  return path
}

/** 系统打开文件 / 打开所在文件夹（桌面端走 lan_open_file 系统命令；Web 端退化下载） */
function openLocally(path: string) {
  const a = getTauriAPI()
  a.openFile?.(path)
}
function openFolderOf(path: string) {
  const a = getTauriAPI()
  a.openFileFolder?.(path)
}

/** 主入口：下载（Web 浏览器）/ 接收并打开（桌面端） */
async function downloadFile(m: any) {
  if (!m.fileId) return
  try {
    // 桌面端：接收落盘（im_received 目录），按钮变「打开」
    if (isDesktop) {
      if (!getDl(m.fileId)) await receiveFile(m)
      openLocally(getDl(m.fileId))
      return
    }
    // Web 浏览器：GET 下载（带 im token）
    const token = await ensureImToken() ?? getToken()
    const headers: Record<string, string> = {}
    if (token) headers['Authorization'] = `Bearer ${token}`
    const base = getImHttpBase()
    const res = await fetch(`${base}/api/im/file/${m.fileId}`, { headers })
    if (!res.ok) {
      alert('下载失败: HTTP ' + res.status)
      return
    }
    const blob = await res.blob()
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = m.fileName || fileLabel(m) || 'download'
    document.body.appendChild(a)
    a.click()
    a.remove()
    URL.revokeObjectURL(url)
  } catch (e: any) {
    alert('下载失败: ' + (e?.message || e))
  }
}

// ===== 事件监听 =====
let unsubs: Array<() => void> = []
onMounted(async () => {
  const unsubMessage = await api.imOnMessage((data: any) => {
    // 收到的消息可能是 { message: {...} } 包装或裸 message
    const msg = data?.message || data
    if (!msg?.id) return
    // 桌面端：收到文件消息 → 自动接收落盘（对齐 LAN 体验：收完即"打开"）
    if (isDesktop && msg.type === 'file' && msg.fileId && msg.senderId !== props.currentUserId && !getDl(msg.fileId)) {
      receiveFile(msg).then(() => {
        const target = messages.value.find(m => m.id === msg.id)
        if (target) target.__received = true // 触发按钮区刷新
      }).catch((e: any) => console.error('[IM] 自动接收失败', e))
    }
    // 当前会话 → 直接追加
    if (props.peer && msg.conversationId === props.peer.id) {
      if (!messages.value.some(m => m.id === msg.id)) {
        messages.value.push(msg)
        if (isScrolledToBottom.value) {
          scrollToBottom()
          emit('mark-read', props.peer.id, msg.id)
        }
      }
    }
    emit('refresh-conversations')
  })
  const unsubFile = await api.imOnFile((data: any) => {
    // 文件事件：completed 时刷新会话列表（消息已由 im:message 推送）
    if (data?.action === 'completed' || data?.action === 'preparing') {
      emit('refresh-conversations')
    }
  })
  const unsubRead = await api.imOnRead((data: any) => {
    if (props.peer && data?.conversationId === props.peer.id) {
      const id = data.messageId
      const target = messages.value.find(m => m.id === id)
      if (target) target.status = 'read'
    }
  })
  unsubs = [unsubMessage, unsubFile, unsubRead]
})

// 切换会话
watch(() => props.peer?.id, (nid) => {
  if (nid) { loadMessages(nid); scrollToBottom() }
  // 切换会话/关闭时也要清掉上一次的错误，否则新会话会显示旧错误
  else { messages.value = []; beforeId.value = undefined; noMore.value = false; loadError.value = '' }
})

onUnmounted(() => { unsubs.forEach(u => u()) })

// ===== 工具 =====
function arrayBufferToBase64(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf)
  let bin = ''
  const chunk = 0x8000
  for (let i = 0; i < bytes.length; i += chunk) {
    bin += String.fromCharCode.apply(null, Array.from(bytes.subarray(i, i + chunk)) as any)
  }
  return btoa(bin)
}

async function sha256File(file: File): Promise<string> {
  const buf = await file.arrayBuffer()
  const digest = await crypto.subtle.digest('SHA-256', buf)
  return Array.from(new Uint8Array(digest)).map(b => b.toString(16).padStart(2, '0')).join('')
}

function isImageFile(name: string): boolean {
  const ext = name.split('.').pop()?.toLowerCase() || ''
  return ['jpg', 'jpeg', 'png', 'gif', 'webp', 'bmp', 'svg'].includes(ext)
}

function fileLabel(m: any): string {
  const mm = m.content?.match(/\[文件\]\s*([^\s(]+)/)
  return mm ? mm[1] : (m.content || '文件')
}

function formatSize(n: number): string {
  if (n >= 1024 * 1024) return (n / 1024 / 1024).toFixed(1) + ' MB'
  if (n >= 1024) return (n / 1024).toFixed(1) + ' KB'
  return n + ' B'
}

function formatTime(iso?: string): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (isNaN(d.getTime())) return ''
  return d.toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' })
}
</script>