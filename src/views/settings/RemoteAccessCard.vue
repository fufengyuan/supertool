<template>
  <div class="bg-base-100 border border-base-content/10 rounded-xl p-5 flex flex-col gap-4">
    <!-- 标题 + 安全提示 -->
    <div class="flex items-center gap-2 font-semibold text-sm text-base-content">
      <SvgIcon name="globe" size="15" />
      <span>远程访问</span>
      <span v-if="enabled" class="badge badge-success badge-sm">已启用</span>
      <span v-else class="badge badge-ghost badge-sm">未启用</span>
    </div>

    <div class="px-3 py-2 rounded-md text-xs border bg-warning/10 text-warning border-warning/30 leading-relaxed">
      <b>配对设备拥有完全控制权。</b>配对成功后该设备可访问你的全部数据与配置，等同于本机操作。
      只配对你自己的设备；不再使用时请在下方「逐设备撤销」或点「停止远程访问」。
    </div>

    <!-- 管理面仅本机 -->
    <div v-if="!isLoopback" class="px-3 py-2 rounded-md text-xs border bg-info/10 text-info border-info/30">
      配对面板仅限本机使用。请在运行 SuperTool 的这台电脑上打开本页面。
    </div>

    <!-- 后端不可达：明确提示，避免用户对着「加载中...」干等 -->
    <div v-if="!backendReachable" class="px-3 py-2 rounded-md text-xs border bg-error/10 text-error border-error/30 leading-relaxed">
      无法连接后端服务，状态未知。请确认 SuperTool 服务正在运行（本机 Web 服务端口
      <code class="font-mono">14200</code>），稍后会自动重试。
    </div>

    <template v-else>
      <!-- 状态区 -->
      <div class="flex items-center justify-between text-xs">
        <span class="text-base-content/60">{{ phaseLabel }}</span>
        <span class="text-base-content/60">
          设备 {{ deviceCount }} 台 · 在线 {{ onlineCount }}
        </span>
      </div>

      <!-- 未绑定局域网提示 -->
      <div v-if="!lanAvailable && !publicUrl" class="px-3 py-2 rounded-md text-xs border bg-error/10 text-error border-error/30 leading-relaxed">
        服务当前仅绑定回环地址，手机无法直连。请用 <code class="font-mono">--host 0.0.0.0</code> 启动，
        或开启下方「公网隧道」。
      </div>

      <!-- 操作按钮 -->
      <div class="flex flex-wrap gap-2">
        <button
          class="btn btn-primary btn-sm"
          :disabled="busy || (!lanAvailable && !publicUrl)"
          @click="generateQr"
        >
          {{ busy ? '生成中...' : qrDataUrl ? '刷新二维码' : '生成二维码' }}
        </button>
        <button
          v-if="!tunnelOn"
          class="btn btn-outline btn-sm"
          :disabled="busy"
          @click="startTunnel"
        >
          开启公网隧道
        </button>
        <button v-else class="btn btn-outline btn-sm" :disabled="busy" @click="stopTunnel">
          关闭公网隧道
        </button>
        <button class="btn btn-ghost btn-sm text-error" :disabled="busy" @click="stopAll">
          停止远程访问
        </button>
      </div>

      <!-- 二维码 -->
      <div v-if="qrDataUrl" class="flex flex-col items-center gap-2 py-1">
        <img :src="qrDataUrl" alt="配对二维码" class="w-48 h-48 rounded-lg bg-white p-2" />
        <div class="text-xs text-base-content/60 text-center break-all max-w-full px-2">
          {{ pairUrl }}
        </div>
        <div class="flex gap-2">
          <button class="btn btn-ghost btn-xs" @click="copyPairUrl">复制配对链接</button>
        </div>
        <div v-if="tokenExpiresAt" class="text-[11px] text-base-content/50">
          链接有效期至 {{ formatTime(tokenExpiresAt) }}（过期后请刷新二维码）
        </div>
      </div>

      <!-- 固定地址（命名隧道）配置 -->
      <div class="flex flex-col gap-2 pt-1 border-t border-base-content/10">
        <button
          class="flex items-center gap-1 text-xs font-semibold text-base-content/70 hover:text-base-content"
          @click="showNamedConfig = !showNamedConfig"
        >
          <SvgIcon :name="showNamedConfig ? 'chevronDown' : 'chevronRight'" size="11" />
          固定公网地址（进阶）
          <span v-if="namedConfigured" class="badge badge-success badge-xs ml-1">已启用</span>
        </button>

        <template v-if="showNamedConfig">
          <p class="text-[11px] text-base-content/50 leading-relaxed">
            默认的「快速隧道」每次启动都会换一个随机地址，手机书签会失效。
            配置 Cloudflare 命名隧道后地址固定不变，扫一次码长期可用。
          </p>

          <label class="flex items-center gap-2 cursor-pointer">
            <input type="checkbox" v-model="namedEnabled" class="checkbox checkbox-xs checkbox-primary" />
            <span class="text-[11px] text-base-content/70">使用固定地址</span>
          </label>

          <div v-if="namedEnabled" class="flex flex-col gap-2">
            <div>
              <label class="text-[10px] font-medium text-base-content/70 block mb-1">
                固定公网地址
              </label>
              <input
                v-model="namedPublicUrl"
                class="input input-bordered input-xs w-full text-[11px] font-mono"
                placeholder="https://supertool.你的域名.com"
              />
            </div>
            <div>
              <label class="text-[10px] font-medium text-base-content/70 block mb-1">
                隧道 Token
                <span v-if="namedTokenConfigured && !namedToken" class="text-success ml-1">
                  （已配置，留空则保留）
                </span>
              </label>
              <input
                v-model="namedToken"
                type="password"
                name="cf-tunnel-token"
                autocomplete="off"
                class="input input-bordered input-xs w-full text-[11px] font-mono"
                :placeholder="namedTokenConfigured ? '已配置（留空不修改）' : '粘贴 Cloudflare 隧道 Token'"
              />
            </div>
            <details class="text-[11px] text-base-content/50">
              <summary class="cursor-pointer hover:text-base-content/70">怎么获取 Token 和地址？</summary>
              <ol class="list-decimal ml-4 mt-1.5 space-y-1 leading-relaxed">
                <li>把域名托管到 Cloudflare（免费）</li>
                <li>Zero Trust → Networks → Tunnels → 新建隧道</li>
                <li>添加 Public Hostname，指向 <code class="font-mono">http://127.0.0.1:14200</code></li>
                <li>复制隧道 Token 与上面的域名，填到此处</li>
              </ol>
            </details>
            <button
              class="btn btn-outline btn-xs self-start"
              :disabled="busy"
              @click="saveNamedConfig"
            >
              保存配置
            </button>
          </div>
        </template>
      </div>

      <!-- 隧道状态 -->
      <div v-if="tunnelOn || tunnelState !== 'off'" class="text-xs flex flex-col gap-1.5">
        <!-- 启动中：进度条 + 阶段文案 + 预期时长 -->
        <div v-if="tunnelState === 'starting'" class="flex flex-col gap-1">
          <progress
            class="progress progress-primary w-full h-1.5"
            :value="tunnelPercent"
            max="100"
          ></progress>
          <div class="flex items-center justify-between text-[11px] text-base-content/60">
            <span>{{ tunnelPhaseLabel }}</span>
            <span>通常需要 3~15 秒</span>
          </div>
          <span v-if="publicUrl" class="font-mono text-[11px] break-all text-base-content/70">{{ publicUrl }}</span>
        </div>

        <!-- 运行中 / 其他终态：文字 + URL -->
        <template v-else>
          <span class="text-base-content/60">
            隧道：{{ tunnelLabel }}
          </span>
          <span v-if="publicUrl" class="font-mono text-[11px] break-all text-base-content/70">{{ publicUrl }}</span>
        </template>
        <span v-if="tunnelHint" class="text-[11px] text-warning whitespace-pre-line">{{ tunnelHint }}</span>
      </div>

      <!-- 设备列表 -->
      <div class="flex flex-col gap-2">
        <div class="text-xs font-semibold text-base-content/70">已配对设备</div>
        <div v-if="devices.length === 0" class="text-xs text-base-content/50 py-1">
          暂无设备配对。生成二维码后用手机扫描即可。
        </div>
        <div
          v-for="d in devices"
          :key="d.id"
          class="flex items-center justify-between px-3 py-2 rounded-lg border border-base-content/10"
        >
          <div class="flex flex-col min-w-0">
            <span class="text-xs font-medium truncate">
              <span
                class="inline-block w-1.5 h-1.5 rounded-full mr-1.5 align-middle"
                :class="d.online ? 'bg-success' : 'bg-base-content/30'"
              ></span>
              {{ deviceName(d) }}
            </span>
            <span class="text-[11px] text-base-content/50">
              配对 {{ formatTime(d.createdAt) }} · 最后活跃 {{ formatTime(d.lastSeenAt) }}
            </span>
          </div>
          <button class="btn btn-ghost btn-xs text-error shrink-0" :disabled="busy" @click="revoke(d.id)">
            撤销
          </button>
        </div>
      </div>
    </template>

    <!-- 反馈气泡：必须放在 v-if/v-else 之外。
         历史 bug：它原本在 `v-else`（后端可达分支）内部，而 `refresh` 失败会把
         `backendReachable` 置 false → 整个 v-else 不渲染 → generateQr/stopTunnel
         等操作刚设置的错误文案被一并隐藏，用户点了按钮「毫无反应」。 -->
    <div
      v-if="message"
      class="px-3 py-1.5 rounded-md text-xs border"
      :class="{
        'bg-success/10 text-success border-success/30': messageType === 'success',
        'bg-error/10 text-error border-error/30': messageType === 'error',
      }"
    >
      {{ message }}
    </div>
  </div>
</template>

<script setup lang="ts">
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed, onMounted, onUnmounted, ref } from 'vue'
import qr from 'qrcode-generator'
import { remoteApi } from '@/utils/tauri-api'
import { applyMobileAdaptation, isPortraitTouchDevice } from '@/utils/mobile-adapt'
import { phaseLabel as tunnelPhaseText, progressPercent, nextTunnelOn, shouldKeepPolling, shouldRegenQrForPublicUrl } from './tunnelProgress'

interface RemoteDevice {
  id: string
  createdAt: number
  lastSeenAt: number
  online: boolean
  userAgent?: string
}

interface RemoteStatus {
  enabled: boolean
  phase: string
  lanAvailable: boolean
  lanAddresses: string[]
  publicUrl?: string
  tokenId?: string
  tokenExpiresAt?: number
  deviceCount: number
  onlineCount: number
  devices: RemoteDevice[]
  tunnel: {
    state: string
    phase?: string
    startedAtMs?: number
    attempt?: number
    url?: string
    reason?: string
    hint?: string
  }
  cloudflaredPath?: string
  controlNote: string
}

const status = ref<RemoteStatus | null>(null)
const qrDataUrl = ref('')
const pairUrl = ref('')
const tokenExpiresAt = ref<number | null>(null)
const busy = ref(false)
const message = ref('')
const messageType = ref<'success' | 'error'>('success')
const tunnelOn = ref(false)

/* ---------- 固定地址（命名隧道）配置 ---------- */
/** 配置面板是否展开。 */
const showNamedConfig = ref(false)
/** 是否启用固定地址。 */
const namedEnabled = ref(false)
/** 固定公网地址（如 https://supertool.example.com）。 */
const namedPublicUrl = ref('')
/** 隧道 token；留空表示「不修改已配置的凭据」。 */
const namedToken = ref('')
/** 后端是否已存有 token（**不回传明文**，只回布尔）。 */
const namedTokenConfigured = ref(false)
/** 是否已启用固定地址（用于标题上的徽标）。 */
const namedConfigured = computed(() => namedEnabled.value && namedTokenConfigured.value)

/** 读取隧道配置（token 明文不返回，只告知是否已配置）。 */
async function loadNamedConfig() {
  try {
    const res = await remoteApi<{
      enabled: boolean
      publicUrl: string
      tokenConfigured: boolean
      mode: string
    }>('tunnel-config')
    if (res.success && res.data) {
      namedEnabled.value = res.data.enabled
      namedPublicUrl.value = res.data.publicUrl || ''
      namedTokenConfigured.value = res.data.tokenConfigured
      namedToken.value = ''
      // 没显式展开时，若已配置则自动展开，便于用户看到当前设置
      if (res.data.enabled) { showNamedConfig.value = true }
    }
  } catch (e) {
    console.warn('[远程访问] 读取隧道配置失败:', e)
  }
}

/** 保存隧道配置。校验失败由后端返回原因（如地址不合法）。 */
async function saveNamedConfig() {
  busy.value = true
  message.value = ''
  try {
    const body: Record<string, unknown> = {
      enabled: namedEnabled.value,
      publicUrl: namedPublicUrl.value,
    }
    // 只在用户输入了新 token 时才提交该字段：undefined 等价于「保留原值」
    if (namedToken.value.trim()) { body.token = namedToken.value.trim() }
    const res = await remoteApi('tunnel-config', { method: 'POST', body })
    if (res.success) {
      message.value = namedEnabled.value
        ? '固定地址配置已保存。点「开启公网隧道」将使用该地址。'
        : '已关闭固定地址，将回退为随机地址（快速隧道）。'
      messageType.value = 'success'
      await loadNamedConfig()
      await refresh()
    } else {
      message.value = res.error || '保存失败'
      messageType.value = 'error'
    }
  } catch (e) {
    message.value = `保存失败：${e instanceof Error ? e.message : String(e)}`
    messageType.value = 'error'
  } finally {
    busy.value = false
  }
}
/** 长轮询定时器：设备在线状态（10s，页面隐藏时暂停）。 */
let pollTimer: ReturnType<typeof setInterval> | null = null
/** 隧道启动期间的高频轮询（1s），终态或卸载时清理。 */
let tunnelTimer: ReturnType<typeof setInterval> | null = null
/** 每秒推进的「当前时间」，驱动进度条与「已等待 N 秒」文案刷新。 */
const nowMs = ref(Date.now())

// 管理面仅回环：非回环（公网/局域网打开的桌面浏览器）不给配对入口
const isLoopback = computed(() => {
  if (typeof location === 'undefined') return true
  const h = location.hostname
  return h === '127.0.0.1' || h === 'localhost' || h === '::1' || h === '[::1]'
})

const enabled = computed(() => status.value?.enabled ?? false)
const lanAvailable = computed(() => status.value?.lanAvailable ?? false)
const publicUrl = computed(() => status.value?.publicUrl)
const deviceCount = computed(() => status.value?.deviceCount ?? 0)
const onlineCount = computed(() => status.value?.onlineCount ?? 0)
const devices = computed(() => status.value?.devices ?? [])
const tunnelState = computed(() => status.value?.tunnel?.state ?? 'off')
const tunnelHint = computed(() => {
  const t = status.value?.tunnel
  if (!t) return ''
  if (t.state === 'failed') return t.reason || '隧道启动失败，将自动重试'
  if (t.state === 'binaryMissing') return t.hint || ''
  return ''
})

const PHASE_LABELS: Record<string, string> = {
  'lan-required': '未绑定局域网（二维码不可用）',
  stopped: '已停止',
  waiting: '等待设备连接',
  connected: '已连接',
  disconnected: '设备离线',
}

const phaseLabel = computed(() =>
  status.value ? PHASE_LABELS[status.value.phase] || status.value.phase : '加载中...',
)

const TUNNEL_LABELS: Record<string, string> = {
  off: '已关闭',
  starting: '启动中...',
  running: '运行中',
  failed: '启动失败（自动重试中）',
  binaryMissing: '未找到 cloudflared',
}

const tunnelLabel = computed(() => TUNNEL_LABELS[tunnelState.value] || tunnelState.value)

/** 当前隧道状态片段（进度推算与阶段文案的输入）。 */
const tunnelInfo = computed(() => status.value?.tunnel)

/** 进度条百分比（启动中按已用时长推算，running → 100，其余 → 0）。 */
const tunnelPercent = computed(() =>
  progressPercent({
    state: tunnelState.value,
    phase: tunnelInfo.value?.phase,
    startedAtMs: tunnelInfo.value?.startedAtMs,
    nowMs: nowMs.value,
  }),
)

/** 启动阶段文案（含「已等待 N 秒」与「第 N 次重试」）。 */
const tunnelPhaseLabel = computed(() =>
  tunnelPhaseText({
    state: tunnelState.value,
    phase: tunnelInfo.value?.phase,
    startedAtMs: tunnelInfo.value?.startedAtMs,
    attempt: tunnelInfo.value?.attempt,
    nowMs: nowMs.value,
  }),
)

/** 由 User-Agent 推断设备名（回退到短 id）。 */
function deviceName(d: RemoteDevice): string {
  const ua = d.userAgent || ''
  if (/iPhone/i.test(ua)) return 'iPhone'
  if (/iPad/i.test(ua)) return 'iPad'
  if (/Android.*Mobile/i.test(ua)) return 'Android 手机'
  if (/Android/i.test(ua)) return 'Android 平板'
  if (/Macintosh/i.test(ua)) return 'Mac'
  if (/Windows/i.test(ua)) return 'Windows 电脑'
  if (/Linux/i.test(ua)) return 'Linux 电脑'
  return '未知设备'
}

function formatTime(ms: number): string {
  const d = new Date(ms)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

/** 用 qrcode-generator 渲染成 dataURL（与开发工具里的二维码工具同源用法）。 */
function renderQr(text: string) {
  const code = qr(0, 'M')
  code.addData(text)
  code.make()
  const count = code.getModuleCount()
  const cell = 6
  const margin = cell * 3
  const size = count * cell + margin * 2
  const canvas = document.createElement('canvas')
  canvas.width = size
  canvas.height = size
  const ctx = canvas.getContext('2d')
  if (!ctx) return
  ctx.fillStyle = '#FFFFFF'
  ctx.fillRect(0, 0, size, size)
  ctx.fillStyle = '#000000'
  for (let r = 0; r < count; r++) {
    for (let c = 0; c < count; c++) {
      if (code.isDark(r, c)) {
        ctx.fillRect(margin + c * cell, margin + r * cell, cell, cell)
      }
    }
  }
  qrDataUrl.value = canvas.toDataURL('image/png')
}

/** 状态接口连续失败次数（用于「连接失败」提示与退避）。 */
const statusFailStreak = ref(0)
/** 后端是否可达；false 时界面给出明确提示而非静默「加载中」。 */
const backendReachable = ref(true)

async function refresh() {
  let res: { success: boolean; data?: RemoteStatus; error?: string }
  try {
    res = await remoteApi<RemoteStatus>('status')
  } catch (e) {
    // remoteApi 内部已兜底，走到这里说明是意外异常：不要让 busy 卡死
    res = { success: false, error: e instanceof Error ? e.message : '请求异常' }
  }
  if (!res.success || !res.data) {
    statusFailStreak.value += 1
    // 首次失败就提示（不必等阈值），避免用户对着「加载中...」干等
    if (statusFailStreak.value === 1) {
      backendReachable.value = false
      message.value = `无法连接后端服务：${res.error || '未知错误'}`
      messageType.value = 'error'
    }
    return
  }
  if (!backendReachable.value) {
    // 恢复可达：清掉错误提示（仅当当前提示就是连接错误时）
    backendReachable.value = true
    if (/无法连接后端服务/.test(message.value)) { message.value = '' }
  }
  statusFailStreak.value = 0

  status.value = res.data
  const st = res.data.tunnel?.state ?? 'off'
  const pub = res.data.publicUrl
  // 状态机决策见 tunnelProgress.ts（纯函数，含历史 bug 的回归说明）
  tunnelOn.value = nextTunnelOn({ state: st, publicUrl: pub, tunnelOn: tunnelOn.value })

  // 隧道就绪后，若二维码仍指向非公网地址则重铸（否则用户扫到的是局域网旧码）
  if (shouldRegenQrForPublicUrl({ state: st, publicUrl: pub, tunnelOn: tunnelOn.value, pairUrl: pairUrl.value })) {
    void regenQrForPublicUrl()
  }

  // 状态驱动轮询开关：启动中/启动请求已发出 → 保持高频刷新，终态即停
  if (shouldKeepPolling({ state: st, publicUrl: pub, tunnelOn: tunnelOn.value })) startTunnelPolling()
  else stopTunnelPolling()
}

/** 隧道就绪后重铸二维码（复用已有令牌的 base 换成公网地址）。 */
let regenning = false
async function regenQrForPublicUrl() {
  if (regenning) return
  regenning = true
  try {
    const res = await remoteApi<{ url: string; expiresAt: number }>('pair', {
      method: 'POST',
      body: { autoTunnel: true },
    })
    if (res.success && res.data) {
      pairUrl.value = res.data.url
      tokenExpiresAt.value = res.data.expiresAt
      renderQr(res.data.url)
      message.value = '公网隧道已就绪，二维码已自动更新为公网地址，可直接扫码配对。'
      messageType.value = 'success'
    }
    // 失败不打断流程：隧道仍可用，用户可手动点「刷新二维码」重试
  } catch (e) {
    console.warn('[远程访问] 自动重铸二维码失败:', e)
  } finally {
    regenning = false
  }
}

/**
 * 启动期间的进度驱动 + 状态轮询。
 *
 * 拆成两个节拍（此前是「1s 定时器里既走时钟又发请求」，启动 15 秒要打 15 次
 * `/api/remote/status`，而状态实际只变 1~2 次）：
 * - **1s**：仅推进本地时钟 `nowMs`（进度条与「已等待 N 秒」靠它，纯前端计算，零请求）
 * - **`TUNNEL_POLL_MS`(3s)**：拉取后端状态，请求量降到 1/3
 *
 * 状态真正变化时由 `refresh` 内部立即调整轮询开关，不必依赖这里的高频。
 */
const TUNNEL_TICK_MS = 1000
const TUNNEL_POLL_MS = 3000

function startTunnelPolling() {
  if (tunnelTimer) return
  nowMs.value = Date.now()
  let sinceLastPoll = 0
  tunnelTimer = setInterval(() => {
    // 时钟每拍都走：进度条平滑、文案的秒数连续增长
    nowMs.value = Date.now()
    sinceLastPoll += TUNNEL_TICK_MS
    if (sinceLastPoll >= TUNNEL_POLL_MS) {
      sinceLastPoll = 0
      void refresh()
    }
  }, TUNNEL_TICK_MS)
}

/** 停止高频轮询（终态或组件卸载时调用，避免定时器泄漏）。 */
function stopTunnelPolling() {
  if (tunnelTimer) {
    clearInterval(tunnelTimer)
    tunnelTimer = null
  }
}

async function generateQr() {
  busy.value = true
  message.value = ''
  try {
    const res = await remoteApi<{
      url: string
      token: string
      expiresAt: number
      base: string
    }>('pair', { method: 'POST', body: { autoTunnel: tunnelOn.value } })
    if (!res.success || !res.data) {
      message.value = res.error || '生成失败'
      messageType.value = 'error'
      return
    }
    pairUrl.value = res.data.url
    tokenExpiresAt.value = res.data.expiresAt
    renderQr(res.data.url)
    message.value = '二维码已生成。用手机扫码即可配对（令牌有效期 10 分钟）。'
    messageType.value = 'success'
    await refresh()
  } catch (e) {
    message.value = `生成二维码失败：${e instanceof Error ? e.message : String(e)}`
    messageType.value = 'error'
  } finally {
    busy.value = false
  }
}

async function startTunnel() {
  busy.value = true
  message.value = ''
  try {
    // ⚠️ 必须先置位 tunnelOn，再调 generateQr —— generateQr 内部以
    // `autoTunnel: tunnelOn.value` 提交，若顺序反了（先请求后置位），
    // 请求里读到的是 false，隧道永远不会被启动，界面只会生成一张
    // 指向局域网地址的二维码（历史 bug：表现为「怎么老是开启不了公网访问」）。
    tunnelOn.value = true
    await generateQr()
    message.value = '公网隧道启动中，进度见下方（通常 3~15 秒）。URL 就绪后二维码会自动更新。'
    messageType.value = 'success'
  } catch (e) {
    message.value = `启动隧道失败：${e instanceof Error ? e.message : String(e)}`
    messageType.value = 'error'
  } finally {
    busy.value = false
  }
}

async function stopTunnel() {
  busy.value = true
  try {
    const res = await remoteApi('stop', { method: 'POST', body: {} })
    if (res.success) {
      tunnelOn.value = false
      qrDataUrl.value = ''
      pairUrl.value = ''
      tokenExpiresAt.value = null
      message.value = '已停止远程访问并关闭隧道。'
      messageType.value = 'success'
      await refresh()
    } else {
      message.value = res.error || '停止失败'
      messageType.value = 'error'
    }
  } catch (e) {
    message.value = `停止失败：${e instanceof Error ? e.message : String(e)}`
    messageType.value = 'error'
  } finally {
    busy.value = false
  }
}

async function stopAll() {
  busy.value = true
  try {
    const res = await remoteApi('stop', { method: 'POST', body: {} })
    if (res.success) {
      qrDataUrl.value = ''
      pairUrl.value = ''
      tokenExpiresAt.value = null
      tunnelOn.value = false
      message.value = '已停止远程访问：全部设备已撤销，隧道已关闭。'
      messageType.value = 'success'
      await refresh()
    } else {
      message.value = res.error || '停止失败'
      messageType.value = 'error'
    }
  } catch (e) {
    message.value = `停止失败：${e instanceof Error ? e.message : String(e)}`
    messageType.value = 'error'
  } finally {
    busy.value = false
  }
}

async function revoke(deviceId: string) {
  busy.value = true
  try {
    const res = await remoteApi('revoke', { method: 'POST', body: { deviceId } })
    message.value = res.success ? '设备已撤销（其下一次请求即被切断）。' : res.error || '撤销失败'
    messageType.value = res.success ? 'success' : 'error'
    await refresh()
  } catch (e) {
    message.value = `撤销失败：${e instanceof Error ? e.message : String(e)}`
    messageType.value = 'error'
  } finally {
    busy.value = false
  }
}

async function copyPairUrl() {
  if (!pairUrl.value) return
  try {
    await navigator.clipboard.writeText(pairUrl.value)
    message.value = '配对链接已复制'
    messageType.value = 'success'
  } catch {
    message.value = '复制失败，请手动选中复制'
    messageType.value = 'error'
  }
}

onMounted(async () => {
  // 移动端竖屏访问设置页时启用触控适配（与桌面端同一份界面）。
  // 包 try：适配失败不应阻断状态加载（只是视觉调整）。
  try {
    if (isPortraitTouchDevice()) applyMobileAdaptation()
  } catch (e) {
    console.warn('[远程访问] 移动端适配失败:', e)
  }
  await refresh()
  // 载入固定地址配置（token 明文不回传，只回「是否已配置」）
  void loadNamedConfig()
  // 轻量轮询：设备在线状态与隧道状态变化（10s，页面隐藏时暂停）
  pollTimer = setInterval(() => {
    if (typeof document !== 'undefined' && document.hidden) return
    void refresh()
  }, 10_000)
})

onUnmounted(() => {
  if (pollTimer) clearInterval(pollTimer)
  stopTunnelPolling()
})
</script>
