<script setup lang="ts">
/**
 * LocalSend 面板：与手机上的 LocalSend App 互通（收发文件）。
 *
 * 协议说明：LocalSend 是开源局域网传输协议，手机端装现成 App 即可，
 * 我们只做兼容实现（UDP 组播发现 + HTTP 接收）。
 *
 * 挂在消息页的「文件互传」入口下。
 */
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open as openDialog } from '@tauri-apps/plugin-dialog'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow'
import SvgIcon from '../../components/ui/SvgIcon.vue'

interface LocalSendStatus {
  running: boolean
  httpPort: number
  alias: string
  receiveDir: string
  receivedCount: number
  fingerprint: string
}

interface ReceivedFile {
  id: string
  fileName: string
  size: number
  path: string
  senderAlias: string
  senderIp: string
  receivedAt: number
  fileType?: string
}

/** 文本消息（手机端「发送消息」实际是发 text/plain） */
interface TextMessage {
  id: string
  content: string
  senderIp: string
  receivedAt: number
  path: string
}

interface PeerLite {
  alias: string
  fingerprint: string
  ip: string
  port: number
  deviceType: string
  /** http 或 https —— 新版 LocalSend 默认 https，必须按对端协议连接 */
  protocol?: string
}

const status = ref<LocalSendStatus | null>(null)
/** 当前页：send 发送 / receive 接收 / settings 设置（对齐官方三段式） */
const page = ref<'send' | 'receive' | 'settings'>('send')
/** 自动启动进行中（用于界面提示，避免用户以为没反应） */
const autoStarting = ref(false)
/** 拖拽悬停中（高亮提示） */
const dragOver = ref(false)
/** 剪贴板识别出的内容（等待用户确认） */
interface ClipSnapshot {
  kind: 'text' | 'image'
  text: string
  path: string
  size: number
  fileName: string
}
const clipPending = ref<ClipSnapshot | null>(null)
const clipBusy = ref(false)
/** 拖入的待发送文件（等待确认） */
const droppedFiles = ref<string[]>([])
const files = ref<ReceivedFile[]>([])
const peers = ref<PeerLite[]>([])
const loading = ref(false)
const error = ref('')
const aliasDraft = ref('')
const pinDraft = ref('')
/** 当前弹窗展示的文本消息 */
const activeText = ref<TextMessage | null>(null)
const copied = ref(false)
const sending = ref(false)
const sendResult = ref('')

const unlisteners: UnlistenFn[] = []

const running = computed(() => status.value?.running ?? false)
/** 指纹只显示前 12 位（完整值太长，界面上放不下） */
const shortFingerprint = computed(() => {
  const fp = status.value?.fingerprint || ''
  return fp.length > 12 ? fp.slice(0, 12) + '…' : fp || '—'
})

async function refresh() {
  loading.value = true
  error.value = ''
  try {
    status.value = await invoke<LocalSendStatus>('localsend_status')
    files.value = await invoke<ReceivedFile[]>('localsend_received')
    // 拉取后端已记录的已知设备：补齐"监听器建立/启动之前"错过的事件，
    // 否则启动瞬间已发现的对端不会出现在界面上。
    const known = await invoke<PeerLite[]>('localsend_peers')
    if (known.length > 0) {
      const merged = [...known]
      for (const p of peers.value) {
        if (!merged.some((m) => m.fingerprint === p.fingerprint)) merged.push(p)
      }
      peers.value = merged.slice(0, 50)
    }
    if (status.value && !aliasDraft.value) aliasDraft.value = status.value.alias
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function start() {
  loading.value = true
  error.value = ''
  try {
    status.value = await invoke<LocalSendStatus>('localsend_start')
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function saveAlias() {
  const v = aliasDraft.value.trim()
  if (!v) return
  try {
    await invoke('localsend_set_alias', { alias: v })
    await refresh()
  } catch (e) {
    error.value = String(e)
  }
}

async function savePin() {
  try {
    await invoke('localsend_set_pin', { pin: pinDraft.value })
    pinDraft.value = ''
  } catch (e) {
    error.value = String(e)
  }
}

async function openFile(path: string) {
  try {
    await invoke('localsend_open_file', { path })
  } catch (e) {
    error.value = String(e)
  }
}

async function revealFile(path: string) {
  try {
    await invoke('localsend_reveal_file', { path })
  } catch (e) {
    error.value = String(e)
  }
}

/** 打开文本消息弹窗（消息类内容直接展示，不让用户去磁盘找文件） */
async function showText(id: string) {
  try {
    activeText.value = await invoke<TextMessage>('localsend_read_text', { id })
    copied.value = false
  } catch (e) {
    error.value = String(e)
  }
}

async function copyText() {
  if (!activeText.value) return
  try {
    await navigator.clipboard.writeText(activeText.value.content)
    copied.value = true
    setTimeout(() => (copied.value = false), 1600)
  } catch {
    // 剪贴板 API 可能被拒，退回手动选中提示
    error.value = '复制失败，请手动选中文本复制'
  }
}

/** 选择文件并发送给指定设备 */
/** 当前选中的目标设备（对齐官方：先选类型，再点设备发送） */
const selectedPeer = ref<PeerLite | null>(null)
/** 正在发送的类型（用于按钮 loading） */
const sendingKind = ref<'' | 'file' | 'folder' | 'text' | 'clipboard'>('')
/** 文本输入弹窗 */
const showTextComposer = ref(false)
const textDraft = ref('')

function selectPeer(p: PeerLite) {
  selectedPeer.value = selectedPeer.value?.fingerprint === p.fingerprint ? null : p
}

async function ensurePeer(): Promise<PeerLite | null> {
  if (!selectedPeer.value) {
    sendResult.value = '请先点击下方的设备选中接收方'
    return null
  }
  return selectedPeer.value
}

async function doSend(
  kind: 'file' | 'folder' | 'text' | 'clipboard',
  call: (peer: PeerLite) => Promise<{ success: boolean; message: string }>,
) {
  const peer = await ensurePeer()
  if (!peer) return
  sendingKind.value = kind
  sendResult.value = ''
  try {
    const r = await call(peer)
    sendResult.value = r.message
    if (r.success) setTimeout(() => (sendResult.value = ''), 4000)
  } catch (e) {
    sendResult.value = `发送失败: ${e}`
  } finally {
    sendingKind.value = ''
  }
}

/** 发送文件（可多选） */
async function sendFiles() {
  const picked = await openDialog({ multiple: true, title: '选择要发送的文件' })
  if (!picked) return
  const paths = Array.isArray(picked) ? picked : [picked]
  if (paths.length === 0) return
  await doSend('file', (peer) =>
    invoke('localsend_send_file', {
      ip: peer.ip,
      port: peer.port,
      protocol: peer.protocol ?? 'http',
      paths,
    }),
  )
}

/** 发送文件夹 */
async function sendFolder() {
  const picked = await openDialog({ directory: true, multiple: false, title: '选择要发送的文件夹' })
  if (!picked || Array.isArray(picked)) return
  await doSend('folder', (peer) =>
    invoke('localsend_send_folder', {
      ip: peer.ip,
      port: peer.port,
      protocol: peer.protocol ?? 'http',
      dir: picked,
    }),
  )
}

/** 打开文本输入框 */
function openTextComposer() {
  textDraft.value = ''
  showTextComposer.value = true
}

/** 发送文本 */
async function sendText() {
  const content = textDraft.value
  if (!content.trim()) return
  showTextComposer.value = false
  await doSend('text', (peer) =>
    invoke('localsend_send_text', {
      ip: peer.ip,
      port: peer.port,
      protocol: peer.protocol ?? 'http',
      text: content,
    }),
  )
}

/** 发送剪贴板 */
async function sendClipboard() {
  let content = ''
  try {
    content = await navigator.clipboard.readText()
  } catch {
    sendResult.value = '读取剪贴板失败（系统可能未授权）'
    return
  }
  if (!content.trim()) {
    sendResult.value = '剪贴板是空的'
    return
  }
  await doSend('clipboard', (peer) =>
    invoke('localsend_send_clipboard', {
      ip: peer.ip,
      port: peer.port,
      protocol: peer.protocol ?? 'http',
      content,
    }),
  )
}

// ============================================================================
// 拖拽 / 粘贴 / 剪贴板识别
// ============================================================================

/** 读取剪贴板并弹出确认框（不直接发送 —— 用户要先确认内容对不对） */
async function detectClipboard() {
  if (clipBusy.value) return
  clipBusy.value = true
  try {
    const snap = await invoke<ClipSnapshot>('localsend_read_clipboard')
    if (!snap || (snap.kind === 'text' && !snap.text.trim())) {
      error.value = '剪贴板是空的'
      return
    }
    clipPending.value = snap
  } catch (e) {
    error.value = String(e)
  } finally {
    clipBusy.value = false
  }
}

/** 确认发送剪贴板内容 */
async function confirmClipboardSend() {
  const snap = clipPending.value
  if (!snap) return
  clipPending.value = null
  if (snap.kind === 'image') {
    // 图片已落盘，走文件发送流程
    await doSend('file', (peer) =>
      invoke('localsend_send_file', {
        ip: peer.ip,
        port: peer.port,
        protocol: peer.protocol ?? 'http',
        paths: [snap.path],
      }),
    )
  } else {
    await doSend('text', (peer) =>
      invoke('localsend_send_text', {
        ip: peer.ip,
        port: peer.port,
        protocol: peer.protocol ?? 'http',
        text: snap.text,
      }),
    )
  }
}

/** 处理拖入的文件（先让用户确认） */
function handleDroppedFiles(paths: string[]) {
  if (paths.length === 0) return
  droppedFiles.value = paths
}

/** 确认发送拖入的文件 */
async function confirmDroppedSend() {
  const paths = droppedFiles.value
  if (paths.length === 0) return
  droppedFiles.value = []
  await doSend('file', (peer) =>
    invoke('localsend_send_file', {
      ip: peer.ip,
      port: peer.port,
      protocol: peer.protocol ?? 'http',
      paths,
    }),
  )
}

/** 从粘贴事件里提取文件路径（Tauri 的 WebView 在 paste 时可能带 files） */
function pathsFromPasteEvent(ev: ClipboardEvent): string[] {
  const out: string[] = []
  const items = ev.clipboardData?.items
  if (!items) return out
  for (const item of Array.from(items)) {
    if (item.kind === 'file') {
      const f = item.getAsFile()
      // Tauri WebView 里 File 可能带 path 属性（非标准，但 webkit 有）
      const anyFile = f as unknown as { path?: string }
      if (anyFile?.path) out.push(anyFile.path)
    }
  }
  return out
}

/** 全局粘贴监听 */
function onWindowPaste(ev: ClipboardEvent) {
  // 输入框内粘贴不拦截（用户可能只是在打字）
  const target = ev.target as HTMLElement | null
  if (target && /^(INPUT|TEXTAREA)$/.test(target.tagName)) return

  const paths = pathsFromPasteEvent(ev)
  if (paths.length > 0) {
    // 剪贴板里是文件（从访达复制的）→ 走文件发送确认
    handleDroppedFiles(paths)
  } else {
    // 否则读系统剪贴板（文本或图片）
    void detectClipboard()
  }
}

/** 判断某条记录是否是文本消息 */
function isText(rec: ReceivedFile): boolean {
  const ft = (rec.fileType || '').toLowerCase()
  const name = rec.fileName.toLowerCase()
  const textish = ft.startsWith('text/') || name.endsWith('.txt') || name.endsWith('.md') || !ft
  return textish && rec.size <= 64 * 1024
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`
}

function formatTime(secs: number): string {
  const d = new Date(secs * 1000)
  return d.toLocaleString()
}

onMounted(async () => {
  // ★ 顺序关键：**先挂事件监听，再启动服务**。
  //   反过来的话，启动瞬间对端可能立刻发 register/宣告，
  //   事件在监听器建立之前就发出 → 界面永远空白。
  //   （2026-12-04 在 tauri setup 里自动启动踩过这个坑：那时页面还没挂载，
  //    事件全丢，用户看到的现象是"等半天看不到设备，手动点反而立刻能查到"。）
  unlisteners.push(
    await listen<ReceivedFile>('localsend-file-received', (ev) => {
      files.value = [ev.payload, ...files.value].slice(0, 200)
      void refresh()
    }),
  )
  unlisteners.push(
    await listen<TextMessage>('localsend-text-received', (ev) => {
      // 收到文本立即弹窗展示（这是消息，不是文件）
      activeText.value = ev.payload
      copied.value = false
    }),
  )
  unlisteners.push(
    await listen<PeerLite>('localsend-peer-found', (ev) => {
      const p = ev.payload
      const idx = peers.value.findIndex((x) => x.fingerprint === p.fingerprint)
      if (idx >= 0) peers.value[idx] = p
      else peers.value = [p, ...peers.value].slice(0, 50)
    }),
  )

  // 拉一次当前状态（可能已在别处启动过 → 直接显示运行中，不重复启动）
  await refresh()

  // ★ 自动启动：监听器已就绪，此刻启动不会有事件丢失。
  //   幂等由后端保证：已启动直接返回端口；并发调用由 starting 标志串行化。
  //   失败（如 53317/53318 被占）会把可操作的原因写到 error，界面上能看到。
  if (!running.value) {
    autoStarting.value = true
    try {
      await start()
    } catch (e) {
      // start() 内部已处理错误并写入 error，这里兜底防未捕获
      if (!error.value) error.value = String(e)
    } finally {
      autoStarting.value = false
    }
  }

  // ── 拖拽上传（Tauri 原生事件，比 HTML5 drag 可靠：能拿到真实路径）──
  try {
    const win = getCurrentWebviewWindow()
    const unlistenDrag = await win.onDragDropEvent(({ payload }) => {
      if (payload.type === 'enter' || payload.type === 'over') {
        dragOver.value = true
      } else if (payload.type === 'drop') {
        dragOver.value = false
        const paths = (payload as { paths?: string[] }).paths
        if (paths && paths.length > 0) handleDroppedFiles(paths)
      } else if (payload.type === 'leave') {
        dragOver.value = false
      }
    })
    unlisteners.push(unlistenDrag)
  } catch (e) {
    // 拖拽不可用不影响其它功能
    console.warn('[lanshare] 拖拽监听注册失败', e)
  }

  // ── 粘贴上传（Cmd/Ctrl+V）──
  window.addEventListener('paste', onWindowPaste)
})

onUnmounted(() => {
  for (const un of unlisteners) un()
  window.removeEventListener('paste', onWindowPaste)
})
</script>

<template>
  <div class="ls-root">
    <!-- 页面切换（对齐官方：发送 / 接收 / 设置） -->
    <div class="ls-pagenav">
      <button
        v-for="t in [
          { id: 'send', label: '发送', icon: 'upload' },
          { id: 'receive', label: '接收', icon: 'download' },
          { id: 'settings', label: '设置', icon: 'settings' },
        ]"
        :key="t.id"
        class="ls-pagebtn"
        :class="{ active: page === t.id }"
        @click="page = t.id as 'send' | 'receive' | 'settings'"
      >
        <SvgIcon :name="t.icon" :size="15" />
        <span>{{ t.label }}</span>
      </button>

      <div class="ls-pagestatus">
        <span class="ls-dot" :class="{ on: running, pending: autoStarting }"></span>
        <span>{{ running ? '运行中' : autoStarting ? '正在启动…' : '未启动' }}</span>
        <button
          v-if="!running && !autoStarting"
          class="ls-startbtn"
          :disabled="loading"
          @click="start"
        >
          启动服务
        </button>
      </div>
    </div>

    <!-- ══════════════════ 发送页 ══════════════════ -->
    <div v-if="page === 'send'" class="ls-body">
      <h3 class="ls-h3">选择</h3>

      <div class="ls-sendgrid">
        <button class="ls-sendcard" :disabled="!!sendingKind" @click="sendFiles">
          <SvgIcon name="file" :size="26" />
          <span class="ls-sendlabel">{{ sendingKind === 'file' ? '发送中…' : '文件' }}</span>
        </button>
        <button class="ls-sendcard" :disabled="!!sendingKind" @click="sendFolder">
          <SvgIcon name="folder" :size="26" />
          <span class="ls-sendlabel">{{ sendingKind === 'folder' ? '发送中…' : '文件夹' }}</span>
        </button>
        <button class="ls-sendcard" :disabled="!!sendingKind" @click="openTextComposer">
          <SvgIcon name="fileText" :size="26" />
          <span class="ls-sendlabel">文本</span>
        </button>
        <button class="ls-sendcard" :disabled="!!sendingKind" @click="sendClipboard">
          <SvgIcon name="clipboard" :size="26" />
          <span class="ls-sendlabel">{{ sendingKind === 'clipboard' ? '发送中…' : '剪贴板' }}</span>
        </button>
      </div>

      <!-- 拖拽 / 粘贴 提示区 -->
      <div class="ls-dropzone" :class="{ active: dragOver }">
        <SvgIcon name="upload" :size="18" />
        <span v-if="dragOver">松开即可发送</span>
        <span v-else>
          把文件拖到这里，或按 <kbd>⌘V</kbd> 粘贴
          <button class="ls-linkbtn" :disabled="clipBusy" @click="detectClipboard">
            {{ clipBusy ? '读取中…' : '识别剪贴板' }}
          </button>
        </span>
      </div>

      <div class="ls-peershead">
        <h3 class="ls-h3" style="margin: 0">附近的设备</h3>
        <button class="ls-iconbtn" title="刷新" @click="refresh">
          <SvgIcon name="refreshCw" :size="15" />
        </button>
      </div>

      <p v-if="sendResult" class="ls-result">{{ sendResult }}</p>

      <div v-if="peers.length === 0" class="ls-empty">
        <SvgIcon name="wifi" :size="30" />
        <p>暂无设备</p>
        <span>请确认手机与电脑连同一 Wi-Fi，且手机 App 已打开</span>
      </div>

      <ul v-else class="ls-peerlist">
        <li
          v-for="p in peers"
          :key="p.fingerprint"
          class="ls-peercard"
          :class="{ selected: selectedPeer?.fingerprint === p.fingerprint }"
          @click="selectPeer(p)"
        >
          <div class="ls-peeravatar">
            <SvgIcon :name="p.deviceType === 'mobile' ? 'smartphone' : 'monitor'" :size="20" />
          </div>
          <div class="ls-peerinfo">
            <span class="ls-peername">{{ p.alias }}</span>
            <span class="ls-peertags">
              <em>{{ (p.protocol || 'http').toUpperCase() }}</em>
              <em>{{ p.deviceType === 'mobile' ? '手机' : '电脑' }}</em>
            </span>
          </div>
          <span v-if="selectedPeer?.fingerprint === p.fingerprint" class="ls-peercheck">
            <SvgIcon name="check" :size="16" />
          </span>
        </li>
      </ul>
    </div>

    <!-- ══════════════════ 接收页 ══════════════════ -->
    <div v-if="page === 'receive'" class="ls-body">
      <div class="ls-infogrid">
        <div class="ls-infoitem">
          <span class="ls-infolabel">本机名称</span>
          <span class="ls-infovalue">{{ status?.alias || '—' }}</span>
        </div>
        <div class="ls-infoitem">
          <span class="ls-infolabel">HTTP 端口</span>
          <span class="ls-infovalue">{{ status?.httpPort || '—' }}</span>
        </div>
        <div class="ls-infoitem">
          <span class="ls-infolabel">接收目录</span>
          <span class="ls-infovalue mono" :title="status?.receiveDir">{{ status?.receiveDir || '—' }}</span>
        </div>
        <div class="ls-infoitem">
          <span class="ls-infolabel">已接收</span>
          <span class="ls-infovalue">{{ files.length }} 个</span>
        </div>
      </div>

      <h3 class="ls-h3">已接收文件</h3>

      <div v-if="files.length === 0" class="ls-empty">
        <SvgIcon name="inbox" :size="30" />
        <p>还没有收到文件</p>
        <span>手机发送时会自动出现在这里</span>
      </div>

      <ul v-else class="ls-filelist">
        <li v-for="f in files" :key="f.id" class="ls-filerow">
          <div class="ls-fileicon">
            <SvgIcon :name="isText(f) ? 'fileText' : 'file'" :size="18" />
          </div>
          <div class="ls-fileinfo">
            <span class="ls-filename">{{ isText(f) ? '文本消息' : f.fileName }}</span>
            <span class="ls-filemeta">
              {{ formatSize(f.size) }} · 来自 {{ f.senderAlias || f.senderIp }} ·
              {{ formatTime(f.receivedAt) }}
            </span>
          </div>
          <button v-if="isText(f)" class="ls-ghostbtn" @click="showText(f.id)">查看</button>
          <template v-else>
            <button class="ls-ghostbtn" @click="openFile(f.path)">打开</button>
            <button class="ls-ghostbtn" @click="revealFile(f.path)">定位</button>
          </template>
        </li>
      </ul>
    </div>

    <!-- ══════════════════ 设置页 ══════════════════ -->
    <div v-if="page === 'settings'" class="ls-body">
      <h3 class="ls-h3">设备信息</h3>

      <div class="ls-formrow">
        <label>设备名称</label>
        <input v-model="aliasDraft" class="ls-input" placeholder="其他设备看到的名字" />
        <button class="ls-savebtn" :disabled="loading" @click="saveAlias">保存</button>
      </div>

      <div class="ls-formrow">
        <label>访问 PIN</label>
        <input v-model="pinDraft" class="ls-input" placeholder="留空 = 不校验（仅局域网）" />
        <button class="ls-savebtn" :disabled="loading" @click="savePin">设置</button>
      </div>

      <p class="ls-hint">
        设置 PIN 后，其他设备发送文件时必须输入该 PIN 才能传过来。仅建议在公共网络下使用。
      </p>

      <h3 class="ls-h3">网络信息</h3>
      <div class="ls-infogrid">
        <div class="ls-infoitem">
          <span class="ls-infolabel">HTTP 端口</span>
          <span class="ls-infovalue">{{ status?.httpPort || '—' }}</span>
        </div>
        <div class="ls-infoitem">
          <span class="ls-infolabel">协议版本</span>
          <span class="ls-infovalue">2.0</span>
        </div>
        <div class="ls-infoitem">
          <span class="ls-infolabel">接收目录</span>
          <span class="ls-infovalue mono" :title="status?.receiveDir">{{ status?.receiveDir || '—' }}</span>
        </div>
        <div class="ls-infoitem">
          <span class="ls-infolabel">指纹</span>
          <span class="ls-infovalue mono">{{ shortFingerprint }}</span>
        </div>
      </div>
    </div>

    <!-- 错误提示 -->
    <p v-if="error" class="ls-error">{{ error }}</p>

    <!-- 剪贴板识别确认弹窗（自动读取后让用户确认，不直接发送） -->
    <div
      v-if="clipPending"
      class="fixed inset-0 bg-black/50 flex items-center justify-center z-[10000] p-6"
      @click.self="clipPending = null"
    >
      <div class="bg-base-100 rounded-xl shadow-2xl w-full max-w-[560px] flex flex-col overflow-hidden border border-base-300">
        <div class="flex items-center justify-between px-5 py-3.5 border-b border-base-300">
          <div class="flex items-center gap-2 text-sm font-semibold">
            <SvgIcon :name="clipPending.kind === 'image' ? 'image' : 'fileText'" :size="15" />
            <span>检测到剪贴板{{ clipPending.kind === 'image' ? '图片' : '文本' }}</span>
          </div>
          <button class="btn btn-ghost btn-xs" @click="clipPending = null">✕</button>
        </div>

        <div class="px-5 py-4 text-sm">
          <template v-if="clipPending.kind === 'image'">
            <p class="opacity-70 mb-2">图片已保存到临时文件，确认后发送：</p>
            <p class="font-mono text-xs opacity-60 break-all">
              {{ clipPending.fileName }}（{{ formatSize(clipPending.size) }}）
            </p>
          </template>
          <template v-else>
            <p class="opacity-70 mb-2">文本预览（前 300 字）：</p>
            <pre class="whitespace-pre-wrap break-words text-xs leading-relaxed bg-base-200 rounded-lg p-3 max-h-[240px] overflow-y-auto select-text">{{ clipPending.text.slice(0, 300) }}{{ clipPending.text.length > 300 ? '…' : '' }}</pre>
          </template>
        </div>

        <div class="flex gap-2 justify-end px-5 pb-4">
          <button class="btn btn-primary btn-sm" @click="confirmClipboardSend">发送</button>
          <button class="btn btn-outline btn-sm" @click="clipPending = null">取消</button>
        </div>
      </div>
    </div>

    <!-- 拖入文件确认弹窗 -->
    <div
      v-if="droppedFiles.length > 0"
      class="fixed inset-0 bg-black/50 flex items-center justify-center z-[10000] p-6"
      @click.self="droppedFiles = []"
    >
      <div class="bg-base-100 rounded-xl shadow-2xl w-full max-w-[560px] flex flex-col overflow-hidden border border-base-300">
        <div class="flex items-center justify-between px-5 py-3.5 border-b border-base-300">
          <div class="flex items-center gap-2 text-sm font-semibold">
            <SvgIcon name="file" :size="15" />
            <span>准备发送 {{ droppedFiles.length }} 个文件</span>
          </div>
          <button class="btn btn-ghost btn-xs" @click="droppedFiles = []">✕</button>
        </div>
        <ul class="px-5 py-3 max-h-[260px] overflow-y-auto text-xs space-y-1">
          <li v-for="f in droppedFiles" :key="f" class="font-mono opacity-70 break-all">
            {{ f.split('/').pop() }}
          </li>
        </ul>
        <div class="flex gap-2 justify-end px-5 pb-4">
          <button class="btn btn-primary btn-sm" @click="confirmDroppedSend">发送</button>
          <button class="btn btn-outline btn-sm" @click="droppedFiles = []">取消</button>
        </div>
      </div>
    </div>

    <!-- 文本输入弹窗 -->
    <div
      v-if="showTextComposer"
      class="fixed inset-0 bg-black/50 flex items-center justify-center z-[10000] p-6"
      @click.self="showTextComposer = false"
    >
      <div class="bg-base-100 rounded-xl shadow-2xl w-full max-w-[560px] flex flex-col overflow-hidden border border-base-300">
        <div class="flex items-center justify-between px-5 py-3.5 border-b border-base-300">
          <div class="flex items-center gap-2 text-sm font-semibold">
            <SvgIcon name="fileText" :size="15" />
            <span>发送文本</span>
          </div>
          <button class="btn btn-ghost btn-xs" @click="showTextComposer = false">✕</button>
        </div>
        <textarea
          v-model="textDraft"
          class="textarea textarea-bordered m-4 min-h-[140px] text-sm"
          placeholder="输入要发送的文本…"
        ></textarea>
        <div class="flex gap-2 justify-end px-5 pb-4">
          <button class="btn btn-primary btn-sm" :disabled="!textDraft.trim()" @click="sendText">
            发送
          </button>
          <button class="btn btn-outline btn-sm" @click="showTextComposer = false">取消</button>
        </div>
      </div>
    </div>

    <!-- 文本消息弹窗 -->
    <div
      v-if="activeText"
      class="fixed inset-0 bg-black/50 flex items-center justify-center z-[10000] p-6"
      @click.self="activeText = null"
    >
      <div class="ls-modal bg-base-100 rounded-xl shadow-2xl w-full max-w-[620px] max-h-[85vh] flex flex-col overflow-hidden border border-base-300">
        <div class="flex items-center justify-between px-5 py-3.5 border-b border-base-300">
          <div class="flex items-center gap-2 text-sm font-semibold">
            <SvgIcon name="fileText" :size="15" />
            <span>收到的文本消息</span>
          </div>
          <button class="btn btn-ghost btn-xs" @click="activeText = null">✕</button>
        </div>
        <div class="px-5 pt-2.5 text-[11px] opacity-55">
          来自 {{ activeText.senderIp }} · {{ formatTime(activeText.receivedAt) }}
        </div>
        <div class="mx-5 my-2.5 px-4 py-3.5 rounded-lg bg-base-200 text-sm leading-relaxed whitespace-pre-wrap break-words overflow-y-auto max-h-[320px] select-text">{{ activeText.content }}</div>
        <div class="flex gap-2 justify-end px-5 pb-4">
          <button class="btn btn-primary btn-sm" @click="copyText">
            {{ copied ? '已复制' : '复制内容' }}
          </button>
          <button class="btn btn-outline btn-sm" @click="revealFile(activeText.path)">在文件夹中显示</button>
          <button class="btn btn-outline btn-sm" @click="activeText = null">关闭</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
/* ============================================================
   LocalSend 面板 —— 对齐官方 App 的三段式布局
   （发送 / 接收 / 设置 三个页面，每页只放该功能需要的东西）
   ============================================================ */
.ls-root {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  font-size: 13px;
}

/* ── 页面切换栏 ── */
.ls-pagenav {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 4px 10px;
  border-bottom: 1px solid color-mix(in oklab, currentColor 10%, transparent);
  margin-bottom: 14px;
  flex-shrink: 0;
}

.ls-pagebtn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 7px 16px;
  border-radius: 8px;
  border: 1px solid transparent;
  background: transparent;
  color: inherit;
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  opacity: 0.6;
  transition: all 0.15s;
}
.ls-pagebtn:hover {
  opacity: 1;
  background: color-mix(in oklab, currentColor 8%, transparent);
}
.ls-pagebtn.active {
  opacity: 1;
  font-weight: 600;
  color: var(--color-primary);
  background: color-mix(in oklab, var(--color-primary) 12%, transparent);
  border-color: color-mix(in oklab, var(--color-primary) 28%, transparent);
}

.ls-pagestatus {
  margin-left: auto;
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 12px;
  opacity: 0.75;
}

.ls-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: color-mix(in oklab, currentColor 30%, transparent);
}
.ls-dot.on {
  background: #22c55e;
  box-shadow: 0 0 0 3px color-mix(in oklab, #22c55e 22%, transparent);
}
.ls-dot.pending {
  background: #f59e0b;
  animation: ls-pulse 1s ease-in-out infinite;
}
@keyframes ls-pulse {
  0%, 100% { opacity: 1; }
  50% { opacity: 0.35; }
}

.ls-startbtn {
  margin-left: 4px;
  padding: 4px 12px;
  font-size: 12px;
  border-radius: 7px;
  cursor: pointer;
  border: 1px solid color-mix(in oklab, var(--color-primary) 35%, transparent);
  background: color-mix(in oklab, var(--color-primary) 12%, transparent);
  color: var(--color-primary);
}
.ls-startbtn:hover:not(:disabled) {
  background: color-mix(in oklab, var(--color-primary) 22%, transparent);
}
.ls-startbtn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

/* ── 页面主体 ── */
.ls-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 0 4px 20px;
}

.ls-h3 {
  font-size: 13px;
  font-weight: 600;
  margin: 0 0 10px;
  opacity: 0.9;
}

/* ── 发送：四个大卡片（官方是 2×2 到 4 列的自适应网格） ── */
.ls-sendgrid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
  gap: 10px;
  margin-bottom: 22px;
}

.ls-sendcard {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 9px;
  padding: 22px 12px;
  border-radius: 12px;
  cursor: pointer;
  border: 1px solid color-mix(in oklab, var(--color-primary) 22%, transparent);
  background: color-mix(in oklab, var(--color-primary) 8%, transparent);
  color: var(--color-primary);
  transition: all 0.16s;
}
.ls-sendcard:hover:not(:disabled) {
  background: color-mix(in oklab, var(--color-primary) 16%, transparent);
  border-color: color-mix(in oklab, var(--color-primary) 40%, transparent);
  transform: translateY(-2px);
  box-shadow: 0 6px 16px color-mix(in oklab, var(--color-primary) 15%, transparent);
}
.ls-sendcard:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.ls-sendlabel {
  font-size: 13px;
  font-weight: 500;
}

/* ── 拖拽 / 粘贴区 ── */
.ls-dropzone {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 14px 18px;
  margin-bottom: 18px;
  border-radius: 11px;
  border: 1.5px dashed color-mix(in oklab, currentColor 20%, transparent);
  background: color-mix(in oklab, currentColor 3%, transparent);
  font-size: 12.5px;
  opacity: 0.7;
  transition: all 0.16s;
  text-align: center;
  flex-wrap: wrap;
}
.ls-dropzone.active {
  opacity: 1;
  border-color: var(--color-primary);
  border-style: solid;
  background: color-mix(in oklab, var(--color-primary) 12%, transparent);
  color: var(--color-primary);
  transform: scale(1.01);
}
.ls-dropzone kbd {
  display: inline-block;
  padding: 1px 6px;
  margin: 0 2px;
  font-size: 11px;
  font-family: inherit;
  border-radius: 4px;
  border: 1px solid color-mix(in oklab, currentColor 22%, transparent);
  background: color-mix(in oklab, currentColor 7%, transparent);
}
.ls-linkbtn {
  margin-left: 6px;
  padding: 2px 9px;
  font-size: 12px;
  border-radius: 6px;
  cursor: pointer;
  border: 1px solid color-mix(in oklab, var(--color-primary) 35%, transparent);
  background: color-mix(in oklab, var(--color-primary) 10%, transparent);
  color: var(--color-primary);
}
.ls-linkbtn:hover:not(:disabled) {
  background: color-mix(in oklab, var(--color-primary) 20%, transparent);
}
.ls-linkbtn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

/* ── 附近的设备 ── */
.ls-peershead {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 10px;
}

.ls-iconbtn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  border-radius: 7px;
  border: none;
  background: transparent;
  color: inherit;
  cursor: pointer;
  opacity: 0.55;
}
.ls-iconbtn:hover {
  opacity: 1;
  background: color-mix(in oklab, currentColor 10%, transparent);
}

.ls-peerlist {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.ls-peercard {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 12px 14px;
  border-radius: 11px;
  cursor: pointer;
  border: 1px solid color-mix(in oklab, currentColor 12%, transparent);
  background: color-mix(in oklab, var(--color-base-100) 70%, transparent);
  transition: all 0.15s;
}
.ls-peercard:hover {
  border-color: color-mix(in oklab, var(--color-primary) 35%, transparent);
  background: color-mix(in oklab, var(--color-primary) 7%, transparent);
}
.ls-peercard.selected {
  border-color: color-mix(in oklab, var(--color-primary) 55%, transparent);
  background: color-mix(in oklab, var(--color-primary) 13%, transparent);
}

.ls-peeravatar {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 38px;
  height: 38px;
  border-radius: 10px;
  flex-shrink: 0;
  background: color-mix(in oklab, var(--color-primary) 14%, transparent);
  color: var(--color-primary);
}

.ls-peerinfo {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.ls-peername {
  font-size: 13.5px;
  font-weight: 600;
}
.ls-peertags {
  display: flex;
  gap: 6px;
}
.ls-peertags em {
  font-style: normal;
  font-size: 10.5px;
  padding: 1px 7px;
  border-radius: 5px;
  background: color-mix(in oklab, currentColor 10%, transparent);
  opacity: 0.7;
}

.ls-peercheck {
  margin-left: auto;
  color: var(--color-primary);
  display: flex;
}

/* ── 信息网格（接收页 / 设置页共用） ── */
.ls-infogrid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
  gap: 14px 20px;
  padding: 14px 16px;
  margin-bottom: 20px;
  border-radius: 11px;
  border: 1px solid color-mix(in oklab, currentColor 10%, transparent);
  background: color-mix(in oklab, var(--color-base-100) 55%, transparent);
}
.ls-infoitem {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.ls-infolabel {
  font-size: 11px;
  opacity: 0.5;
}
.ls-infovalue {
  font-size: 13px;
  font-weight: 500;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ls-infovalue.mono {
  font-family: var(--font-mono, ui-monospace, monospace);
  font-size: 12px;
}

/* ── 已接收文件列表 ── */
.ls-filelist {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.ls-filerow {
  display: flex;
  align-items: center;
  gap: 11px;
  padding: 10px 13px;
  border-radius: 10px;
  border: 1px solid color-mix(in oklab, currentColor 10%, transparent);
  background: color-mix(in oklab, var(--color-base-100) 55%, transparent);
}

.ls-fileicon {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 32px;
  border-radius: 8px;
  flex-shrink: 0;
  background: color-mix(in oklab, currentColor 8%, transparent);
  opacity: 0.75;
}

.ls-fileinfo {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  flex: 1;
}
.ls-filename {
  font-size: 13px;
  font-weight: 500;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ls-filemeta {
  font-size: 11px;
  opacity: 0.5;
}

.ls-ghostbtn {
  padding: 4px 11px;
  font-size: 12px;
  border-radius: 7px;
  cursor: pointer;
  flex-shrink: 0;
  border: 1px solid color-mix(in oklab, currentColor 18%, transparent);
  background: transparent;
  color: inherit;
  transition: all 0.15s;
}
.ls-ghostbtn:hover {
  background: color-mix(in oklab, var(--color-primary) 13%, transparent);
  border-color: color-mix(in oklab, var(--color-primary) 38%, transparent);
  color: var(--color-primary);
}

/* ── 空状态 ── */
.ls-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 42px 20px;
  border-radius: 11px;
  border: 1px dashed color-mix(in oklab, currentColor 16%, transparent);
  opacity: 0.5;
  text-align: center;
}
.ls-empty p {
  margin: 0;
  font-size: 13px;
  font-weight: 500;
}
.ls-empty span {
  font-size: 11.5px;
}

/* ── 设置页表单 ── */
.ls-formrow {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 12px;
}
.ls-formrow label {
  width: 72px;
  font-size: 12.5px;
  opacity: 0.7;
  flex-shrink: 0;
}
.ls-input {
  flex: 1;
  min-width: 0;
  padding: 7px 11px;
  font-size: 12.5px;
  border-radius: 8px;
  border: 1px solid color-mix(in oklab, currentColor 18%, transparent);
  background: color-mix(in oklab, var(--color-base-100) 70%, transparent);
  color: inherit;
  outline: none;
}
.ls-input:focus {
  border-color: color-mix(in oklab, var(--color-primary) 55%, transparent);
}
.ls-savebtn {
  padding: 7px 15px;
  font-size: 12.5px;
  border-radius: 8px;
  cursor: pointer;
  flex-shrink: 0;
  border: 1px solid color-mix(in oklab, var(--color-primary) 35%, transparent);
  background: color-mix(in oklab, var(--color-primary) 12%, transparent);
  color: var(--color-primary);
}
.ls-savebtn:hover:not(:disabled) {
  background: color-mix(in oklab, var(--color-primary) 22%, transparent);
}

.ls-hint {
  margin: 0 0 22px;
  font-size: 11.5px;
  line-height: 1.55;
  opacity: 0.45;
}

/* ── 结果 / 错误提示 ── */
.ls-result {
  margin: 0 0 12px;
  padding: 8px 13px;
  font-size: 12px;
  border-radius: 8px;
  /* 发送失败的诊断是多行的（结论 + 底层错误），这里要保留换行 */
  white-space: pre-line;
  background: color-mix(in oklab, var(--color-info) 13%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-info) 30%, transparent);
}
.ls-error {
  margin: 10px 0 0;
  padding: 10px 14px;
  font-size: 12.5px;
  line-height: 1.6;
  border-radius: 8px;
  background: color-mix(in oklab, var(--color-error) 13%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-error) 32%, transparent);
  color: var(--color-error);
  font-weight: 500;
}

/* ── 弹窗兜底最小高度 ── */
.ls-modal {
  min-height: 200px;
}
</style>
