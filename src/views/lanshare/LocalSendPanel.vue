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
async function pickAndSend(peer: PeerLite) {
  const picked = await openDialog({ multiple: true, title: '选择要发送的文件' })
  if (!picked) return
  const paths = Array.isArray(picked) ? picked : [picked]
  if (paths.length === 0) return

  sending.value = true
  sendResult.value = ''
  try {
    const r = await invoke<{ success: boolean; message: string }>('localsend_send_file', {
      ip: peer.ip,
      port: peer.port,
      paths,
    })
    sendResult.value = r.message
    if (r.success) {
      setTimeout(() => (sendResult.value = ''), 4000)
    }
  } catch (e) {
    sendResult.value = `发送失败: ${e}`
  } finally {
    sending.value = false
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
  // ★ 顺序很重要：**先挂监听，再启动服务**。
  //   反过来的话，启动瞬间对端可能立刻发 register/宣告，事件在监听器
  //   建立之前就发出了 → 界面永远空白（2026-12-04 用户实测现象）。
  unlisteners.push(
    await listen<ReceivedFile>('localsend-file-received', (ev) => {
      files.value = [ev.payload, ...files.value].slice(0, 200)
      void refresh()
    }),
  )
  unlisteners.push(
    await listen<TextMessage>('localsend-text-received', (ev) => {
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

  await refresh()

  // 打开页面即启动服务（幂等，已启动会直接返回）。
  // 这是**唯一的启动入口** —— 不在应用 setup 里启动，因为那时界面还没挂载，
  // 收到的事件无处可去。
  if (!running.value) {
    await start()
    await refresh()
  }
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
        <li v-for="p in peers" :key="p.fingerprint" class="peer-row">
          <span class="peer-icon">{{ p.deviceType === 'mobile' ? '📱' : '💻' }}</span>
          <span class="peer-alias">{{ p.alias }}</span>
          <span class="peer-ip font-mono">{{ p.ip }}:{{ p.port }}</span>
          <button class="btn-send" :disabled="sending" @click="pickAndSend(p)">
            {{ sending ? '发送中…' : '发送文件' }}
          </button>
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

    <!-- 文本消息弹窗（手机发的「消息」在这里展示，可复制） -->
    <div v-if="activeText" class="modal-mask" @click.self="activeText = null">
      <div class="modal-box">
        <div class="modal-head">
          <div class="modal-title">
            <span class="modal-icon">💬</span>
            <span>收到的文本消息</span>
          </div>
          <button class="modal-close" @click="activeText = null">✕</button>
        </div>

        <div class="modal-meta">
          来自 {{ activeText.senderIp }} · {{ formatTime(activeText.receivedAt) }}
        </div>

        <div class="modal-content">{{ activeText.content }}</div>

        <div class="modal-actions">
          <button class="btn-primary" @click="copyText">
            {{ copied ? '✓ 已复制' : '复制内容' }}
          </button>
          <button class="btn-outline" @click="revealFile(activeText.path)">在文件夹中显示</button>
          <button class="btn-outline" @click="activeText = null">关闭</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.lanshare-root {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.card-section {
  background: color-mix(in oklab, var(--color-base-100) 92%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-base-content) 12%, transparent);
  border-radius: 12px;
  padding: 16px 18px;
}

.section-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 16px;
  margin-bottom: 12px;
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
  gap: 12px;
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

.btn-send {
  font-size: 12px;
  padding: 4px 12px;
  border-radius: 7px;
  cursor: pointer;
  background: color-mix(in oklab, var(--color-primary) 14%, transparent);
  color: var(--color-primary);
  border: 1px solid color-mix(in oklab, var(--color-primary) 32%, transparent);
  flex-shrink: 0;
}
.btn-send:hover:not(:disabled) {
  background: color-mix(in oklab, var(--color-primary) 24%, transparent);
}
.btn-send:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.send-result {
  font-size: 12px;
  padding: 8px 12px;
  border-radius: 8px;
  margin: 0 0 10px;
  background: color-mix(in oklab, var(--color-info) 14%, transparent);
  border: 1px solid color-mix(in oklab, var(--color-info) 32%, transparent);
}

/* 文本消息弹窗 */
.modal-mask {
  position: fixed;
  inset: 0;
  background: color-mix(in oklab, #000 55%, transparent);
  backdrop-filter: blur(3px);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 200;
  padding: 24px;
}

.modal-box {
  width: min(620px, 100%);
  max-height: 80vh;
  display: flex;
  flex-direction: column;
  background: var(--color-base-100);
  border: 1px solid color-mix(in oklab, var(--color-base-content) 16%, transparent);
  border-radius: 14px;
  box-shadow: 0 18px 48px color-mix(in oklab, #000 40%, transparent);
  overflow: hidden;
}

.modal-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 14px 18px;
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
}

.modal-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  font-weight: 600;
}

.modal-icon {
  font-size: 16px;
}

.modal-close {
  background: transparent;
  border: none;
  font-size: 15px;
  cursor: pointer;
  opacity: 0.55;
  padding: 4px 8px;
  border-radius: 6px;
}
.modal-close:hover {
  opacity: 1;
  background: color-mix(in oklab, var(--color-base-content) 8%, transparent);
}

.modal-meta {
  padding: 10px 18px 0;
  font-size: 11px;
  opacity: 0.55;
}

.modal-content {
  margin: 10px 18px;
  padding: 14px 16px;
  border-radius: 10px;
  background: color-mix(in oklab, var(--color-base-200) 70%, transparent);
  font-size: 14px;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-word;
  overflow-y: auto;
  max-height: 46vh;
  user-select: text;
}

.modal-actions {
  display: flex;
  gap: 8px;
  padding: 12px 18px 16px;
  justify-content: flex-end;
}
</style>
