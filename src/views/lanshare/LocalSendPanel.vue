<script setup lang="ts">
/**
 * LocalSend 面板：与手机上的 LocalSend App 互通（收发文件）。
 *
 * 协议说明：LocalSend 是开源局域网传输协议，手机端装现成 App 即可，
 * 我们只做兼容实现（UDP 组播发现 + HTTP 接收）。
 *
 * 挂在「局域网协作」入口下（原局域网功能的位置）。
 */
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open as openDialog } from '@tauri-apps/plugin-dialog'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

interface LocalSendStatus {
  running: boolean
  httpPort: number
  alias: string
  receiveDir: string
  receivedCount: number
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
  // 手动启动模式（2026-12-04 用户要求回退）：
  // 打开页面只挂监听 + 拉状态，**不自动启动服务** —— 用户点「启动服务」按钮才启动。
  // 原因：自动启动的几次尝试都不稳定，手动启动反而"点了立马能查到设备"。
  await refresh()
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
})

onUnmounted(() => {
  for (const un of unlisteners) un()
})
</script>

<template>
  <div class="lanshare-root">
    <!-- 顶部状态卡 -->
    <section class="card-section">
      <div class="section-head">
        <div>
          <h2 class="section-title">LocalSend 文件互传</h2>
          <p class="section-desc">
            手机装任意支持 LocalSend 协议的 App（如 LocalSend 官方 App），与本机互传文件。
          </p>
        </div>
        <div class="flex items-center gap-2">
          <span class="status-pill" :class="running ? 'is-on' : 'is-off'">
            {{ running ? '运行中' : '未启动' }}
          </span>
          <button v-if="!running" class="btn-primary" :disabled="loading" @click="start">
            {{ loading ? '启动中…' : '启动服务' }}
          </button>
          <button v-else class="btn-outline" :disabled="loading" @click="refresh">刷新</button>
        </div>
      </div>

      <p v-if="error" class="error-bar">{{ error }}</p>

      <div v-if="status" class="info-grid">
        <div class="info-item">
          <span class="info-label">本机名称</span>
          <span class="info-value">{{ status.alias }}</span>
        </div>
        <div class="info-item">
          <span class="info-label">HTTP 端口</span>
          <span class="info-value font-mono">{{ status.httpPort || '—' }}</span>
        </div>
        <div class="info-item">
          <span class="info-label">接收目录</span>
          <span class="info-value font-mono truncate" :title="status.receiveDir">
            {{ status.receiveDir }}
          </span>
        </div>
        <div class="info-item">
          <span class="info-label">已接收</span>
          <span class="info-value">{{ status.receivedCount }} 个文件</span>
        </div>
      </div>
    </section>

    <!-- 发送（对齐 LocalSend 官方：四种类型） -->
    <section class="card-section">
      <div class="flex items-center justify-between mb-3">
        <h3 class="section-title-sm" style="margin: 0">选择</h3>
        <span v-if="selectedPeer" class="target-hint">
          发送到：<b>{{ selectedPeer.alias }}</b>
        </span>
        <span v-else class="target-hint muted">请先在下方选中一个设备</span>
      </div>

      <div class="send-grid">
        <button class="send-tile" :disabled="!!sendingKind" @click="sendFiles">
          <span class="send-icon">📄</span>
          <span class="send-label">{{ sendingKind === 'file' ? '发送中…' : '文件' }}</span>
        </button>
        <button class="send-tile" :disabled="!!sendingKind" @click="sendFolder">
          <span class="send-icon">📁</span>
          <span class="send-label">{{ sendingKind === 'folder' ? '发送中…' : '文件夹' }}</span>
        </button>
        <button class="send-tile" :disabled="!!sendingKind" @click="openTextComposer">
          <span class="send-icon">📝</span>
          <span class="send-label">文本</span>
        </button>
        <button class="send-tile" :disabled="!!sendingKind" @click="sendClipboard">
          <span class="send-icon">📋</span>
          <span class="send-label">{{ sendingKind === 'clipboard' ? '发送中…' : '剪贴板' }}</span>
        </button>
      </div>
    </section>

    <!-- 设置 -->
    <section class="card-section">
      <h3 class="section-title-sm">设备设置</h3>
      <div class="settings-row">
        <label class="setting-label">设备名称</label>
        <input v-model="aliasDraft" class="input-box" placeholder="手机端看到的名字" />
        <button class="btn-outline" @click="saveAlias">保存</button>
      </div>
      <div class="settings-row">
        <label class="setting-label">访问 PIN</label>
        <input
          v-model="pinDraft"
          class="input-box"
          type="text"
          placeholder="留空 = 不校验（仅局域网）"
        />
        <button class="btn-outline" @click="savePin">设置</button>
      </div>
    </section>

    <!-- 发现的设备 -->
    <section class="card-section">
      <h3 class="section-title-sm">
        局域网发现的设备
        <span class="count-badge">{{ peers.length }}</span>
      </h3>
      <p v-if="sendResult" class="send-result">{{ sendResult }}</p>
      <p v-if="peers.length === 0" class="empty-hint">
        暂无。请确认手机与电脑在同一 Wi-Fi，且手机 App 已打开。
      </p>
      <ul v-else class="peer-list">
        <li
          v-for="p in peers"
          :key="p.fingerprint"
          class="peer-row"
          :class="{ 'is-selected': selectedPeer?.fingerprint === p.fingerprint }"
          @click="selectPeer(p)"
        >
          <span class="peer-icon">{{ p.deviceType === 'mobile' ? '📱' : '💻' }}</span>
          <div class="peer-info">
            <span class="peer-alias">{{ p.alias }}</span>
            <span class="peer-ip font-mono">
              {{ p.ip }}:{{ p.port }} · {{ (p.protocol || 'http').toUpperCase() }}
            </span>
          </div>
          <span v-if="selectedPeer?.fingerprint === p.fingerprint" class="peer-check">✓</span>
        </li>
      </ul>
    </section>

    <!-- 已接收文件 -->
    <section class="card-section">
      <h3 class="section-title-sm">
        已接收文件
        <span class="count-badge">{{ files.length }}</span>
      </h3>
      <p v-if="files.length === 0" class="empty-hint">还没有收到文件。</p>
      <ul v-else class="file-list">
        <li v-for="f in files" :key="f.id" class="file-row">
          <span class="file-kind">{{ isText(f) ? '💬' : '📄' }}</span>
          <div class="file-main">
            <span class="file-name">{{ isText(f) ? '文本消息' : f.fileName }}</span>
            <span class="file-meta">
              {{ isText(f) ? formatSize(f.size) : formatSize(f.size) }} · 来自
              {{ f.senderAlias || f.senderIp }} · {{ formatTime(f.receivedAt) }}
            </span>
          </div>
          <button v-if="isText(f)" class="btn-ghost-sm" @click="showText(f.id)">查看</button>
          <template v-else>
            <button class="btn-ghost-sm" @click="openFile(f.path)">打开</button>
            <button class="btn-ghost-sm" @click="revealFile(f.path)">定位</button>
          </template>
        </li>
      </ul>
    </section>

    <!-- 文本输入弹窗（发送文本用） -->
    <div
      v-if="showTextComposer"
      class="fixed inset-0 bg-black/50 flex items-center justify-center z-[10000] p-6"
      @click.self="showTextComposer = false"
    >
      <div class="bg-base-100 rounded-xl shadow-2xl w-full max-w-[560px] flex flex-col overflow-hidden border border-base-300">
        <div class="flex items-center justify-between px-5 py-3.5 border-b border-base-300">
          <div class="flex items-center gap-2 text-sm font-semibold">
            <span>📝</span>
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

    <!-- 文本消息弹窗（手机发的「消息」在这里展示，可复制） -->
    <!--
      ★ 必须用 fixed inset-0 + z-[10000] 这组 Tailwind 类（项目统一约定）。
      原因：路由页被 <main class="flex-1 overflow-y-auto"> 包着，
      自定义 CSS 的 position:fixed 会被这个滚动容器裁剪 ——
      表现就是"有遮罩层但看不到窗口"。加 .fixed 后 styles.css 的
      `main > :not(.fixed)` 规则也不会再干涉宽度。
    -->
    <div
      v-if="activeText"
      class="fixed inset-0 bg-black/50 flex items-center justify-center z-[10000] p-6"
      @click.self="activeText = null"
    >
      <div class="ls-modal bg-base-100 rounded-xl shadow-2xl w-full max-w-[620px] max-h-[85vh] flex flex-col overflow-hidden border border-base-300">
        <div class="flex items-center justify-between px-5 py-3.5 border-b border-base-300">
          <div class="flex items-center gap-2 text-sm font-semibold">
            <span>💬</span>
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
            {{ copied ? '✓ 已复制' : '复制内容' }}
          </button>
          <button class="btn btn-outline btn-sm" @click="revealFile(activeText.path)">在文件夹中显示</button>
          <button class="btn btn-outline btn-sm" @click="activeText = null">关闭</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.lanshare-root {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.card-section {
  background: color-mix(in oklab, var(--color-base-100) 92%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-base-content) 12%, transparent);
  border-radius: 10px;
  padding: 10px 14px;
}

.section-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 16px;
  margin-bottom: 8px;
}

.section-title {
  font-size: 15px;
  font-weight: 600;
  margin: 0 0 4px;
}

.section-title-sm {
  font-size: 14px;
  font-weight: 600;
  margin: 0 0 10px;
  display: flex;
  align-items: center;
  gap: 8px;
}

.section-desc {
  font-size: 12px;
  opacity: 0.65;
  margin: 0;
  max-width: 620px;
}

.status-pill {
  font-size: 12px;
  padding: 3px 10px;
  border-radius: 999px;
  border: 1px solid transparent;
}
.status-pill.is-on {
  background: color-mix(in oklab, var(--color-success) 18%, transparent);
  color: var(--color-success);
  border-color: color-mix(in oklab, var(--color-success) 35%, transparent);
}
.status-pill.is-off {
  background: color-mix(in oklab, var(--color-base-content) 8%, transparent);
  opacity: 0.7;
}

.btn-primary,
.btn-outline,
.btn-ghost-sm {
  font-size: 13px;
  padding: 6px 14px;
  border-radius: 8px;
  cursor: pointer;
  transition: all 0.15s;
}
.btn-primary {
  background: var(--color-primary);
  color: var(--color-primary-content);
  border: 1px solid var(--color-primary);
}
.btn-primary:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.btn-outline {
  background: transparent;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 22%, transparent);
}
.btn-outline:hover {
  border-color: var(--color-primary);
  color: var(--color-primary);
}
.btn-ghost-sm {
  background: transparent;
  border: none;
  color: var(--color-primary);
  padding: 4px 8px;
}
.btn-ghost-sm:hover {
  background: color-mix(in oklab, var(--color-primary) 12%, transparent);
}

.error-bar {
  background: color-mix(in oklab, var(--color-error) 14%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-error) 35%, transparent);
  color: var(--color-error);
  font-size: 12px;
  padding: 8px 12px;
  border-radius: 8px;
  margin: 0 0 12px;
}

.info-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 8px 12px;
}

.info-item {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.info-label {
  font-size: 11px;
  opacity: 0.55;
  text-transform: uppercase;
  letter-spacing: 0.04em;
}
.info-value {
  font-size: 13px;
  font-weight: 500;
}
.truncate {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.settings-row {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 8px;
}
.setting-label {
  font-size: 12px;
  opacity: 0.7;
  width: 72px;
  flex-shrink: 0;
}
.input-box {
  flex: 1;
  max-width: 360px;
  font-size: 13px;
  padding: 6px 10px;
  border-radius: 8px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 18%, transparent);
  background: color-mix(in oklab, var(--color-base-200) 60%, transparent);
}
.input-box:focus {
  outline: none;
  border-color: var(--color-primary);
}

.count-badge {
  font-size: 11px;
  padding: 1px 7px;
  border-radius: 999px;
  background: color-mix(in oklab, var(--color-primary) 16%, transparent);
  color: var(--color-primary);
}

.empty-hint {
  font-size: 12px;
  opacity: 0.5;
  margin: 0;
}

.peer-list,
.file-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.peer-row {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 13px;
  padding: 8px 10px;
  border-radius: 8px;
  background: color-mix(in oklab, var(--color-base-200) 50%, transparent);
}
.peer-icon {
  font-size: 15px;
}
.peer-alias {
  font-weight: 500;
}
.peer-ip {
  margin-left: auto;
  font-size: 11px;
  opacity: 0.55;
}

.file-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 12px;
  border-radius: 8px;
  background: color-mix(in oklab, var(--color-base-200) 50%, transparent);
}
.file-main {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  flex: 1;
}
.file-name {
  font-size: 13px;
  font-weight: 500;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.file-meta {
  font-size: 11px;
  opacity: 0.55;
}

.font-mono {
  font-family: var(--font-mono, monospace);
}

.file-kind {
  font-size: 14px;
  flex-shrink: 0;
}

/* 四种发送类型（对齐官方：四个方块） */
.send-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 10px;
}

.send-tile {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  padding: 10px 8px;
  border-radius: 10px;
  cursor: pointer;
  background: color-mix(in oklab, var(--color-primary) 10%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-primary) 26%, transparent);
  color: var(--color-primary);
  transition: all 0.15s;
}
.send-tile:hover:not(:disabled) {
  background: color-mix(in oklab, var(--color-primary) 20%, transparent);
  transform: translateY(-1px);
}
.send-tile:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.send-icon {
  font-size: 20px;
  line-height: 1;
}
.send-label {
  font-size: 12px;
  font-weight: 500;
}

.target-hint {
  font-size: 12px;
  opacity: 0.8;
}
.target-hint.muted {
  opacity: 0.45;
}

/* 设备行选中态 */
.peer-row {
  cursor: pointer;
  transition: all 0.15s;
}
.peer-row:hover {
  background: color-mix(in oklab, var(--color-primary) 10%, transparent);
}
.peer-row.is-selected {
  background: color-mix(in oklab, var(--color-primary) 16%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-primary) 40%, transparent);
}
.peer-info {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.peer-check {
  margin-left: auto;
  color: var(--color-primary);
  font-weight: 700;
}

.send-result {
  font-size: 12px;
  padding: 8px 12px;
  border-radius: 8px;
  margin: 0 0 10px;
  background: color-mix(in oklab, var(--color-info) 14%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-info) 32%, transparent);
}

/* 文本消息弹窗：主体用 Tailwind 类实现（固定定位 + z-index），
   这里只兜底最小尺寸，避免内容为空时塌成一条线。 */
.ls-modal {
  min-height: 200px;
}
</style>
