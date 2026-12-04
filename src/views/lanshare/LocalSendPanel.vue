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
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { openPath } from '@tauri-apps/plugin-opener'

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

const unlisteners: UnlistenFn[] = []

const running = computed(() => status.value?.running ?? false)

async function refresh() {
  loading.value = true
  error.value = ''
  try {
    status.value = await invoke<LocalSendStatus>('localsend_status')
    files.value = await invoke<ReceivedFile[]>('localsend_received')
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
    await openPath(path)
  } catch (e) {
    error.value = String(e)
  }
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
  await refresh()
  unlisteners.push(
    await listen<ReceivedFile>('localsend-file-received', (ev) => {
      files.value = [ev.payload, ...files.value].slice(0, 200)
      void refresh()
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
      <p v-if="peers.length === 0" class="empty-hint">
        暂无。请确认手机与电脑在同一 Wi-Fi，且手机 App 已打开。
      </p>
      <ul v-else class="peer-list">
        <li v-for="p in peers" :key="p.fingerprint" class="peer-row">
          <span class="peer-icon">{{ p.deviceType === 'mobile' ? '📱' : '💻' }}</span>
          <span class="peer-alias">{{ p.alias }}</span>
          <span class="peer-ip font-mono">{{ p.ip }}:{{ p.port }}</span>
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
          <div class="file-main">
            <span class="file-name">{{ f.fileName }}</span>
            <span class="file-meta">
              {{ formatSize(f.size) }} · 来自 {{ f.senderAlias || f.senderIp }} ·
              {{ formatTime(f.receivedAt) }}
            </span>
          </div>
          <button class="btn-ghost-sm" @click="openFile(f.path)">打开</button>
        </li>
      </ul>
    </section>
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
</style>
